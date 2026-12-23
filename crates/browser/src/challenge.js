// The check that a site puts before its page, or null: who makes it, what it asks for (`auto` ends by itself,
// `checkbox` has a box to click, `hold` and `puzzle` ask for more, `blocked` is a refusal), and where its box is.
// `scroll` brings the box into view. `at` asks whether the box is what a pointer meets there.
(scroll, at) => {
  const one = select => document.querySelector(select);
  const seen = el => !!el && el.checkVisibility({ visibilityProperty: true, opacityProperty: true });
  const text = () => (document.body?.innerText ?? '').trim();
  const filled = select => [...document.querySelectorAll(select)].some(el => !!el.value);
  const widget = (vendor, el) => {
    if (seen(el) && scroll) el.scrollIntoView({ block: 'center', inline: 'nearest' });
    const box = seen(el) && el.getBoundingClientRect();
    if (!box || box.width < 40 || box.height < 40) return { vendor, kind: 'auto' };
    const hit = at && document.elementFromPoint(at.x, at.y);
    return { vendor, kind: 'checkbox', box: { x: box.x, y: box.y, width: box.width, height: box.height, hit: !!hit && el.contains(hit) } };
  };
  const { title } = document, isShort = () => text().length < 600;

  // Its box is in a closed shadow root: only what holds it can be measured.
  if (window._cf_chl_opt || /^just a moment/i.test(title) || one('#challenge-form,#challenge-running,#cf-challenge-running,#challenge-stage,#challenge-error-text,.cf-browser-verification')) {
    const input = one('input[name="cf-turnstile-response"]');
    return widget('Cloudflare', input?.closest('.cf-turnstile') ?? input?.parentElement);
  }
  if (/^attention required/i.test(title) && one('.cf-error-details,#cf-error-details,.cf-wrapper')) return { vendor: 'Cloudflare', kind: 'blocked' };
  if (one('#px-captcha,#px-captcha-wrapper') || (window._pxAppId && /denied|human/i.test(title))) return { vendor: 'HUMAN', kind: 'hold' };
  if (one('iframe[src*="captcha-delivery.com"]')) return { vendor: 'DataDome', kind: 'puzzle' };
  if (one('script[src*="captcha-delivery.com"]') && isShort()) return { vendor: 'DataDome', kind: 'auto' };
  if (one('#sec-if-cpt-container,#sec-cpt-if,#sec-text-if,#sec-container,script[src*="/_sec/cp_challenge/"]')) return { vendor: 'Akamai', kind: 'auto' };
  if (/^access denied$/i.test(title) && /errors\.edgesuite\.net/i.test(text())) return { vendor: 'Akamai', kind: 'blocked' };
  if (one('form[action*="validateCaptcha"]')) return { vendor: 'Amazon', kind: 'puzzle' };
  if (one('#captcha-container') && (window.AwsWafCaptcha || one('script[src*="awswaf.com"][src*="captcha"]'))) return { vendor: 'AWS WAF', kind: 'puzzle' };
  if (one('script[src*="awswaf.com"][src*="challenge"]') && isShort()) return { vendor: 'AWS WAF', kind: 'auto' };

  // A box alone on its page. The same in a form that an agent came to fill in is the business of that form.
  const re = one('iframe[src*="/recaptcha/"][src*="/anchor"]'), h = one('iframe[src*="hcaptcha.com"][src*="frame=checkbox"]');
  const turnstile = one('.cf-turnstile,input[name="cf-turnstile-response"]');
  if (!re && !h && !turnstile) return null;
  const fields = 'input[type="password"],input[type="email"],input[type="text"],input:not([type]),textarea:not([name$="-response"])';
  if (!location.pathname.startsWith('/sorry/') && (!isShort() || one(fields))) return null;
  const [vendor, answer, frame, puzzle] = re ? ['reCAPTCHA', 'textarea[name="g-recaptcha-response"]', re, 'iframe[src*="/recaptcha/"][src*="/bframe"]']
    : h ? ['hCaptcha', '[name="h-captcha-response"]', h, 'iframe[src*="hcaptcha.com"][src*="frame=challenge"]']
    : ['Turnstile', 'input[name="cf-turnstile-response"]', one('.cf-turnstile') ?? turnstile.parentElement, null];
  if (puzzle && seen(one(puzzle))) return { vendor, kind: 'puzzle' };
  return filled(answer) ? null : widget(vendor, frame);
}

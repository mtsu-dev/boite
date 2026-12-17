// Recognizable formats can occur anywhere in prose. Keep structured values
// (e.g. JWTs, SendGrid keys and private keys) together as one secret.
const formats = [
  /\b(?:sk-|gsk_|hf_|xai-|r8_|pplx-|tvly-|exa-|sk_|AIza|GOCSPX-|pcsk_|lsv2_|nvapi-|xoxe-)[\w-]{16,}/g,
  /\b(?:gh[pousr]_|github_pat_|gl(?:pat|dt|rt|cbt|ptt|soat|oat|ft|agent|imt|ffct)-|npm_|pypi-|nuget_|dckr_pat_|pul-|tfp_)[\w-]{16,}/g,
  /\b(?:AKIA|ASIA)[A-Z0-9]{16}\b/g,
  /\b(?:do[por]_v1_|vercel_|vcp_|nfp_|flyv1_|sb_secret_|sbp_|rnd_|vke_|hvs\.|hvb\.|ya29\.)[\w-]{16,}(?:\.[\w-]+)*/g,
  /\b(?:rk_(?:live|test)_|whsec_|sq0(?:atp|csp)-|shp(?:at|ca|pa|ss)_|xox[baprs]-|xapp-|ntn_|lin_api_|re_)[\w-]{16,}/g,
  /\b(?:secret_|key-)[a-zA-Z0-9]{32,}\b/g,
  /\b(?:eyJ[\w-]{5,}\.[\w-]+\.[\w-]+|SG\.[\w-]{22}\.[\w-]{43}|[MNO][\w-]{22,27}\.[\w-]{6}\.[\w-]{25,})/g,
  /https:\/\/(?:hooks\.slack\.com\/services\/[\w-]+\/[\w-]+|(?:canary\.|ptb\.)?discord(?:app)?\.com\/api(?:\/v\d+)?\/webhooks\/\d+)\/[\w-]{16,}/g,
  /-----BEGIN ((?:RSA |EC |DSA |OPENSSH |ENCRYPTED |PGP )?PRIVATE KEY(?: BLOCK)?)-----[\s\S]{1,16384}?-----END \1-----/g
];

const name = /(?:[a-z][\w-]{0,62})?(?:api[_ -]?key|cl[ée] api|access[_-]?key(?:[_-]?id)?|account[_-]?key|token|secret(?:[_-]?key)?|password|passwd)/;
const argument = /"([^"\r\n]+)"|'([^'\r\n]+)'|([^\s"'`,;)}\]]+)/;
// In a query string & and # terminate a value. In a password they can be literal.
const queryValue = /([^\s"'`,;#&)}\]]+)/;
const assignment = new RegExp(
  String.raw`[?&](?:${name.source}|key|sig)=${queryValue.source}|` +
  String.raw`(?:\b${name.source}["']?[ \t]*[:=][ \t]*|--${name.source}[ \t]+)(?:${argument.source})`, 'gi'
);
// Each capture ends at the end of the match. Preserve the username, header,
// command or access key ID (itself detected above) surrounding it.
const contextual = [
  /(?:\b|\/bot)(\d{6,12}:[\w-]{35})/g,
  /\b(?:bearer|authorization["']?[ \t]*[:=][ \t]*["']?(?:bearer|basic|bot|token|apikey))[ \t]+([\w+~./=-]{8,})/gi,
  /\b(?:AKIA|ASIA)[A-Z0-9]{16}["']?[\s,;:|]{1,4}["']?([a-zA-Z0-9/+]{40})(?![\w/+])/g,
  /\b[a-z][\w+.-]{0,30}:\/\/[^\s/:@]*:([^\s/@]+)(?=@)/gi,
  /(?:^|\s)(?:-u|--user)[ \t]+["']?[^\s:'"]+:([^\s'"]+)/g
];

/** Only guess at unlabelled values when the entire line looks like a list
 * of keys. This keeps hashes in prose and paths in code out of the dialog. */
function opaque(value: string) {
  if (value.startsWith('/') || value.startsWith('sec_paste_')) return false;
  if (/^(?:[\da-f]{32}|[\da-f]{64})$/i.test(value)) return /\d/.test(value) && /[a-f]/i.test(value);
  return /[a-z]/.test(value) && /[A-Z]/.test(value) && /\d/.test(value) && new Set(value).size >= 16;
}

function literal(value: string, unquoted: boolean) {
  if (value.length < 8 || /^(?:secret:sec_|\$|<|\*+|\.+|your[_-]|example|changeme)/i.test(value)) return false;
  if (!unquoted) return true;
  if (/^(?:undefined|null|true|false|none|string)$|^(?:process\.env\.|[a-z_$][\w$.]*[([])/i.test(value)) return false;
  return /\d/.test(value) || !/^[a-z_$][\w$]*(?:\.[\w$]+)+$/i.test(value);
}

export function pastedKeys(text: string) {
  const spans: { start: number; end: number; value: string }[] = [];
  for (const match of text.matchAll(assignment)) {
    const value = match[1] ?? match[2] ?? match[3] ?? match[4]!;
    if (!literal(value, !!match[4]) || /^secret:sec_/i.test(match[0])) continue;
    const start = match.index + match[0].lastIndexOf(value);
    spans.push({ start, end: start + value.length, value });
  }
  for (const pattern of contextual) for (const match of text.matchAll(pattern)) {
    const value = match[1]!;
    // Only skip short lowercase words after a standalone Bearer scheme.
    if (/^bearer[ \t]/i.test(match[0]) && /^[a-z]{8,19}\.?$/.test(value)) continue;
    if (!literal(value, false)) continue;
    const end = match.index + match[0].length;
    spans.push({ start: end - value.length, end, value });
  }
  for (const line of text.matchAll(/^[ \t]*[\w+/-]{24,256}={0,2}(?:[ \t,;]+[\w+/-]{24,256}={0,2})*[ \t]*$/gm)) {
    for (const match of line[0].matchAll(/[\w+/-]+={0,2}/g)) {
      const value = match[0];
      if (!opaque(value)) continue;
      const start = line.index + match.index;
      spans.push({ start, end: start + value.length, value });
    }
  }
  for (const format of formats) for (const match of text.matchAll(format)) {
    if (/^(?:sk|re)(?:[-_][a-z]{1,12}){3,}$/.test(match[0])) continue;
    spans.push({ start: match.index, end: match.index + match[0].length, value: match[0] });
  }
  if (!spans.length) return null;
  const values = new Map<string, number>();
  const pieces: (string | number)[] = [];
  let at = 0;
  for (const { start, end, value } of spans.sort((a, b) => a.start - b.start || b.end - a.end)) {
    if (start < at) continue;
    if (!values.has(value)) values.set(value, values.size);
    pieces.push(text.slice(at, start), values.get(value)!);
    at = end;
  }
  pieces.push(text.slice(at));
  return {
    values: [...values.keys()],
    replace: (refs: string[]) => pieces.map(piece => typeof piece === 'string' ? piece : refs[piece]).join('')
  };
}

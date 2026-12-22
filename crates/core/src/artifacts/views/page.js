(function () {
  var style = document.getElementById("boite-view-theme"), root = document.documentElement, last = 0;
  var still = "*,*::before,*::after{animation-duration:.001ms!important;animation-iteration-count:1!important;transition-duration:.001ms!important}";
  /* The scheme of the page must be that of its frame, or the browser paints a ground of its own over the chat. */
  root.style.setProperty("color-scheme", "var(--boite-view-scheme)", "important");
  function post(type, said) {
    if (window.parent === window) return;
    said.boiteView = 1; said.type = type;
    window.parent.postMessage(said, "*");
  }
  function apply(theme) {
    if (!style || !theme || typeof theme !== "object" || !theme.vars || typeof theme.vars !== "object") return;
    var css = ":root{--boite-view-scheme:" + (theme.scheme === "light" ? "light" : "dark") + ";", name;
    for (name in theme.vars) if (/^--[a-z0-9-]+$/.test(name)) css += name + ":" + String(theme.vars[name]).replace(/[;{}<>]/g, "") + ";";
    style.textContent = css + "}" + (theme.reduced ? still : "");
    if (theme.reduced) root.setAttribute("data-reduced-motion", ""); else root.removeAttribute("data-reduced-motion");
  }
  try {
    var given = /[#&]boite-view=([^&]*)/.exec(location.hash);
    if (given) {
      apply(JSON.parse(decodeURIComponent(given[1])));
      history.replaceState(history.state, "", location.pathname + location.search);
    }
  } catch (error) {}
  function size() {
    var height = Math.ceil(root.scrollHeight > root.clientHeight ? root.scrollHeight : root.getBoundingClientRect().height);
    if (height > 0 && height !== last) { last = height; post("size", { height: height }); }
  }
  window.addEventListener("message", function (event) {
    var said = event.data;
    if (!said || said.boiteView !== 1 || event.source !== window.parent) return;
    if (said.type === "theme") apply(said.theme);
    if (said.type === "font" && window.FontFace && said.data) {
      try {
        var face = new FontFace(String(said.family), said.data, said.descriptors || {});
        document.fonts.add(face); face.load().then(size, size);
      } catch (error) {}
    }
  });
  document.addEventListener("click", function (event) {
    var path = event.composedPath ? event.composedPath() : [], link = null, address, url, i;
    for (i = 0; i < path.length && !link; i++) {
      if (path[i].tagName && /^a$/i.test(path[i].tagName) && (path[i].getAttribute("href") !== null || path[i].getAttribute("xlink:href") !== null)) link = path[i];
    }
    if (!link) return;
    address = link.getAttribute("href") || link.getAttribute("xlink:href") || "";
    if (address.charAt(0) === "#") return;
    event.preventDefault();
    try { url = new URL(address, document.baseURI); } catch (error) { return; }
    if (event.isTrusted && /^https?:$/.test(url.protocol)) post("link", { url: url.href });
  }, true);
  /* Read after every other listener: a page that uses Escape itself keeps it. */
  window.addEventListener("keydown", function (event) {
    if (event.key !== "Escape" || event.isComposing) return;
    setTimeout(function () { if (!event.defaultPrevented) post("escape", {}); }, 0);
  });
  /* A slider is filled up to its thumb, whoever moved it. */
  function fill(slider) {
    var from = parseFloat(slider.min) || 0, to = slider.max === "" ? 100 : parseFloat(slider.max), at = parseFloat(slider.value);
    slider.style.setProperty("--fill", (to > from ? (at - from) / (to - from) * 100 : 0) + "%");
  }
  function fills() { document.querySelectorAll("input[type=range]").forEach(fill); }
  try {
    var value = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
    if (value && value.set) Object.defineProperty(HTMLInputElement.prototype, "value", {
      configurable: true, enumerable: value.enumerable, get: value.get,
      set: function (next) { value.set.call(this, next); if (this.type === "range") fill(this); }
    });
  } catch (error) {}
  document.addEventListener("input", function (event) { if (event.target && event.target.type === "range") fill(event.target); }, true);
  document.addEventListener("DOMContentLoaded", function () {
    fills();
    if (window.MutationObserver && document.body) new MutationObserver(fills).observe(document.body, { childList: true, subtree: true });
    if (window.ResizeObserver && document.body) new ResizeObserver(size).observe(document.body);
    size();
  });
  if (window.ResizeObserver) new ResizeObserver(size).observe(root);
  window.addEventListener("load", function () { size(); post("ready", {}); });
})();

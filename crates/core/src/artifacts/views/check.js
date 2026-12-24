(function () {
  function note(text) { parent.postMessage({ boiteCheck: 1, error: String(text).slice(0, 600) }, "*"); }
  function text(value) {
    if (value instanceof Error) return value.stack || String(value);
    if (typeof value === "string") return value;
    try { return JSON.stringify(value); } catch { return String(value); }
  }
  window.addEventListener("error", function (event) {
    note(text(event.error || event.message || "a script failed") + " (line " + event.lineno + ")");
  });
  window.addEventListener("unhandledrejection", function (event) { note(text(event.reason)); });
  document.addEventListener("securitypolicyviolation", function (event) {
    note(event.blockedURI + " was refused by " + event.violatedDirective + ": a view loads nothing remote (line " + event.lineNumber + ")");
  });
  console.error = function () { note("console.error: " + Array.prototype.map.call(arguments, text).join(" ")); };
  /* The outermost element that ends past the right edge: the frame hides its scrollbars, and nobody would know. */
  function wide() {
    var root = document.documentElement, body = document.body, width = root.clientWidth;
    if (!body || root.scrollWidth <= width + 1) return null;
    function out(one) { var box = one.getBoundingClientRect(); return box.width > 0 && box.right > width + 1; }
    function free(one) {
      if (getComputedStyle(one).position === "fixed") return false;
      for (var up = one.parentElement; up && up !== root; up = up.parentElement) if (getComputedStyle(up).overflowX !== "visible") return false;
      return true;
    }
    var found = out(body) ? body : Array.prototype.find.call(body.getElementsByTagName("*"), function (one) { return out(one) && !out(one.parentElement) && free(one); });
    if (!found) return "the page is " + (root.scrollWidth - 8) + "px wide";
    function name(one) {
      var kind = (one.getAttribute("class") || "").trim().replace(/\s+/g, " ").slice(0, 60);
      return "<" + one.tagName.toLowerCase() + (one.id ? ' id="' + one.id + '"' : "") + (kind ? ' class="' + kind + '"' : "") + ">";
    }
    var around = found !== body && found.parentElement !== body ? " inside " + name(found.parentElement) : "";
    return name(found) + around + " ends " + Math.ceil(found.getBoundingClientRect().right - width + 4) + "px past the right edge";
  }
  window.addEventListener("load", function () {
    parent.postMessage({ boiteCheck: 1, loaded: true }, "*");
    setTimeout(async function () {
      var value;
      try { if (window.boiteCheck) value = await window.boiteCheck(); } catch (error) { note("check script at " + (innerWidth - 2 * BLEED) + "px: " + (error instanceof Error ? error : text(error))); }
      var root = document.documentElement;
      parent.postMessage({ boiteCheck: 1, height: Math.ceil(Math.max(root.scrollHeight > root.clientHeight ? root.scrollHeight : 0, root.getBoundingClientRect().height)), wide: wide(), value: value }, "*");
    }, 400);
  });
})();

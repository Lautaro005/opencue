// Language (English in the HTML, Spanish in data-es), the eyes that follow you, the face that changes
// with each step, and the table of contents. The page reads the same without any of it.
(function () {
  var root = document.documentElement;
  var calm = matchMedia("(prefers-reduced-motion: reduce)");

  /* ---------- Language ---------- */
  var saved = null;
  try { saved = localStorage.getItem("opencue.lang"); } catch (e) {}
  var asked = new URLSearchParams(location.search).get("lang");
  var lang = [asked, saved, (navigator.language || "en").slice(0, 2)].filter(function (l) { return l === "es" || l === "en"; })[0] || "en";

  // Each text keeps its English copy the first time it is swapped. `attr` null means the content.
  function swap(selector, from, attr) {
    document.querySelectorAll(selector).forEach(function (el) {
      var key = "en" + (attr || "Html").replace(/\W/g, "");
      if (!(key in el.dataset)) el.dataset[key] = attr ? el.getAttribute(attr) : el.innerHTML;
      var text = lang === "es" ? el.getAttribute(from) : el.dataset[key];
      if (attr) el.setAttribute(attr, text);
      else el.innerHTML = text;
    });
  }
  function apply() {
    root.lang = lang;
    swap("[data-es]", "data-es", null);
    swap("[data-es-label]", "data-es-label", "aria-label");
    swap("[data-es-content]", "data-es-content", "content");
    swap("[data-es-alt]", "data-es-alt", "alt");
    swap("[data-es-srcset]", "data-es-srcset", "srcset");
    swap("[data-es-src]", "data-es-src", "src");
    document.querySelectorAll(".only-es").forEach(function (el) { el.hidden = lang !== "es"; });
    document.querySelectorAll("[data-lang]").forEach(function (b) {
      b.textContent = lang === "es" ? "English" : "Español";
      b.lang = lang === "es" ? "en" : "es";
    });
    document.dispatchEvent(new CustomEvent("oc:lang", { detail: lang }));
  }
  document.querySelectorAll("[data-lang]").forEach(function (b) {
    b.addEventListener("click", function () {
      lang = lang === "es" ? "en" : "es";
      try { localStorage.setItem("opencue.lang", lang); } catch (e) {}
      apply();
    });
  });
  window.ocLang = function () { return lang; };
  apply();

  // Long commands scroll sideways: let the keyboard reach them.
  document.querySelectorAll(".prose pre").forEach(function (p) { p.tabIndex = 0; });

  /* ---------- Mobile menu ---------- */
  var menu = document.querySelector(".menu");
  if (menu) {
    menu.addEventListener("click", function (e) { if (e.target.closest("nav a")) menu.open = false; });
    document.addEventListener("click", function (e) { if (!menu.contains(e.target)) menu.open = false; });
    document.addEventListener("keydown", function (e) {
      if (e.key === "Escape" && menu.open) { menu.open = false; menu.querySelector("summary").focus(); }
    });
  }

  /* ---------- The cast looks at you ---------- */
  var eyes = [].slice.call(document.querySelectorAll(".cast .look, .row-of .look"));
  var frame = 0, px = 0, py = 0;
  function look() {
    frame = 0;
    eyes.forEach(function (g) {
      var r = g.ownerSVGElement.getBoundingClientRect();
      if (r.bottom < 0 || r.top > innerHeight || !r.width) return;
      var dx = px - (r.left + r.width / 2), dy = py - (r.top + r.width / 2);
      var d = Math.hypot(dx, dy) || 1, k = Math.min(1, d / 160) * 6.5;
      g.setAttribute("transform", "translate(" + ((dx / d) * k - 3).toFixed(2) + " " + ((dy / d) * k - 2).toFixed(2) + ")");
    });
  }
  if (eyes.length && !calm.matches && matchMedia("(hover: hover)").matches) {
    addEventListener("pointermove", function (e) {
      px = e.clientX; py = e.clientY;
      if (!frame) frame = requestAnimationFrame(look);
    }, { passive: true });
  }

  /* ---------- One face, four moments ---------- */
  var stage = document.querySelector(".stage"), steps = document.querySelectorAll("[data-step]");
  if (stage && window.IntersectionObserver) {
    var io = new IntersectionObserver(function (seen) {
      seen.forEach(function (s) { if (s.isIntersecting) stage.dataset.mood = s.target.dataset.step; });
    }, { rootMargin: "-50% 0px -49% 0px" });
    steps.forEach(function (s) { io.observe(s); });
  }

  /* ---------- Where you are in the docs ---------- */
  var links = {};
  document.querySelectorAll(".toc a").forEach(function (a) { links[a.hash.slice(1)] = a; });
  var titles = [].filter.call(document.querySelectorAll(".prose h2[id]"), function (h) { return links[h.id]; });
  if (titles.length && window.IntersectionObserver) {
    var here = new IntersectionObserver(function (seen) {
      seen.forEach(function (s) {
        if (!s.isIntersecting) return;
        Object.keys(links).forEach(function (k) { links[k].removeAttribute("aria-current"); });
        links[s.target.id].setAttribute("aria-current", "true");
      });
    }, { rootMargin: "0px 0px -75% 0px" });
    titles.forEach(function (h) { here.observe(h); });
  }
})();

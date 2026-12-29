// The theme, the tour, the link for phones, and the newest version's number.
(function () {
  "use strict";
  var root = document.documentElement, theme = document.getElementById("theme"), other = document.getElementById("lang");
  function sign() { theme.textContent = root.dataset.theme === "light" ? "☾" : "☀"; }
  sign();
  theme.addEventListener("click", function () {
    root.dataset.theme = root.dataset.theme === "light" ? "dark" : "light"; sign();
    try { localStorage.setItem("theme", root.dataset.theme); } catch (e) { }
  });
  // The other language opens at the same part of the page.
  other.addEventListener("click", function () { other.hash = location.hash; });

  var tabs = [].slice.call(document.querySelectorAll("[data-pic]")), shown = document.getElementById("shown");
  tabs.forEach(function (b) {
    b.addEventListener("click", function () {
      tabs.forEach(function (x) { x.setAttribute("aria-selected", x === b); });
      document.getElementById("said").textContent = b.dataset.say;
      shown.src = b.dataset.pic; shown.alt = b.textContent; document.getElementById("whole").href = b.dataset.pic;
    });
  });

  document.querySelectorAll("[data-send]").forEach(function (b) {
    var words = b.textContent, url = document.querySelector("link[rel=canonical]").href;
    b.addEventListener("click", function () {
      if (navigator.share) { navigator.share({ title: document.title, url: url }).catch(function () { }); return; }
      if (navigator.clipboard) navigator.clipboard.writeText(url).then(function () {
        b.textContent = b.dataset.done; setTimeout(function () { b.textContent = words; }, 2500);
      }, function () { });
    });
  });

  var version = document.getElementById("version");
  fetch("https://api.github.com/repos/" + version.dataset.repo + "/releases/latest")
    .then(function (r) { return r.ok ? r.json() : null; })
    .then(function (j) { if (j && j.tag_name) version.textContent = j.tag_name.replace(/^v/, ""); })
    .catch(function () { });
})();

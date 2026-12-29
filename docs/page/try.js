// The example desktop: a file is right-clicked (or tapped), and FlixRAR's menu does its work.
(function () {
  "use strict";
  var ar = document.documentElement.lang === "ar", at = ar ? "" : "../";
  function say(pair) { return pair[ar ? 0 : 1].replace(/[&<>]/g, function (c) { return { "&": "&amp;", "<": "&lt;", ">": "&gt;" }[c]; }); }
  var folder = '<svg viewBox="0 0 48 48" aria-hidden="true"><path fill="#d98a1f" d="M4 12a4 4 0 0 1 4-4h11l5 5h16a4 4 0 0 1 4 4v4H4z"/><path fill="#ffc04d" d="M4 18h40v18a4 4 0 0 1-4 4H8a4 4 0 0 1-4-4z"/></svg>';
  var archive = '<img src="' + at + 'page/icon.png" alt="">';
  var sheet = '<svg viewBox="0 0 48 48" aria-hidden="true"><path fill="#e8ebf2" d="M10 6a3 3 0 0 1 3-3h16l10 10v29a3 3 0 0 1-3 3H13a3 3 0 0 1-3-3z"/><path fill="#b9c0cf" d="M29 3l10 10H29z"/><path stroke="#8d96a9" stroke-width="2.4" stroke-linecap="round" d="M17 22h15M17 28h15M17 34h9"/></svg>';
  var start = [
    { name: "Holiday.zip", kind: "archive", inside: [["Documents", "folder"], ["plan.txt", "file"]] },
    { name: "Photos.rar", kind: "archive", inside: [["sea.jpg", "file"], ["sunset.jpg", "file"]] },
    { name: "Music", kind: "folder" }];
  var begin = ["ابدأ بالملف \u2068Holiday.zip\u2069", "Start with Holiday.zip"];
  var files = start.slice(), open = -1, back, box = document.querySelector(".desk");

  function base(f) { return f.name.replace(/\.[a-z]+$/, ""); }
  function lines(f) {
    var n = "\u2068" + base(f) + "\u2069";
    return f.kind === "archive"
      ? (f.name === "Holiday.zip" ? [["show", ["فتح باستخدام FlixRAR", "Open with FlixRAR"]]] : []).concat([["here", ["استخراج هنا", "Extract Here"]], ["to", ["استخراج إلى «" + n + "»", 'Extract to "' + n + '"']], ["test", ["فحص الأرشيف", "Test the archive"]]])
      : [["add", ["إضافة إلى «\u2068" + base(f) + ".zip\u2069»", 'Add to "' + base(f) + '.zip"']]];
  }

  function draw(fresh) {
    box.querySelector(".files").innerHTML = files.map(function (f, i) {
      return '<button class="file' + (fresh && fresh.indexOf(f) >= 0 ? " fresh" : "") + '" data-file="' + i + '" aria-haspopup="menu" aria-expanded="false"><span>' + ({ archive: archive, folder: folder, file: sheet })[f.kind] + '</span><bdi>' + f.name + "</bdi></button>";
    }).join("");
    box.querySelector("[data-again]").hidden = files.length === start.length;
  }

  function shut(focus) {
    var m = box.querySelector(".menu");
    if (m) m.remove();
    var b = box.querySelector('[data-file="' + open + '"]');
    if (b) { b.setAttribute("aria-expanded", "false"); if (focus) b.focus(); }
    open = -1;
  }

  function menu(i, x, y) {
    shut();
    if (box.querySelector(".busy, .peek")) return;
    open = i;
    var b = box.querySelector('[data-file="' + i + '"]'), m = document.createElement("div"), area = box.getBoundingClientRect(), spot = b.getBoundingClientRect();
    b.setAttribute("aria-expanded", "true");
    m.className = "menu"; m.setAttribute("role", "menu"); m.setAttribute("aria-label", "FlixRAR");
    m.innerHTML = "<p>" + archive + " FlixRAR</p>" + lines(files[i]).map(function (l) { return '<button role="menuitem" tabindex="-1" data-do="' + l[0] + '">' + say(l[1]) + "</button>"; }).join("");
    box.appendChild(m);
    if (x == null) { x = spot.left + spot.width / 2; y = spot.top + spot.height * 0.6; }
    var rtl = document.documentElement.dir === "rtl", left = x - area.left - (rtl ? m.offsetWidth : 0);
    m.style.left = Math.max(8, Math.min(left, area.width - m.offsetWidth - 8)) + "px";
    m.style.top = Math.max(8, Math.min(y - area.top, area.height - m.offsetHeight - 8)) + "px";
    m.querySelector("button").focus({ preventScroll: true });
  }

  function tell(pair) { box.querySelector(".said").innerHTML = say(pair); }

  function work(f, doing, done, then) {
    var w = document.createElement("div");
    w.className = "busy";
    w.innerHTML = "<p>" + archive + "<bdi>" + f.name + "</bdi></p><p>" + say(doing) + "</p><i><b></b></i>";
    box.appendChild(w); tell(doing); box.querySelector("[data-again]").hidden = true;
    setTimeout(function () { w.remove(); draw(); then(); tell(done); }, matchMedia("(prefers-reduced-motion: reduce)").matches ? 300 : 1500);
  }

  function add(items) {
    var made = items.map(function (it) {
      var old = files.filter(function (f) { return f.name === it[0]; })[0], f = old || { name: it[0], kind: it[1], inside: it[2] };
      if (!old) files.push(f);
      return f;
    });
    draw(made);
    box.querySelector(".fresh").focus({ preventScroll: true });
  }

  function act(what) {
    var i = open, f = files[i], n = "\u2068" + base(f) + "\u2069";
    shut(true);
    if (what === "show") {
      var p = document.createElement("div");
      p.className = "peek";
      p.innerHTML = '<img src="' + at + "readme/" + (ar ? "ar" : "en") + '/archive.png" alt="FlixRAR"><p>' + say(["هكذا تتصفّح الأرشيف دون استخراجه.", "This is how you look inside without extracting."]) + '</p><button class="btn" data-shut>' + say(["إغلاق", "Close"]) + "</button>";
      box.appendChild(p); back = i; p.querySelector("button").focus({ preventScroll: true });
      tell(["", ""]);
    } else if (what === "test") work(f, ["جارٍ الفحص…", "Testing…"], ["الأرشيف سليم.", "The archive is fine."], function () { });
    else if (what === "add") work(f, ["جارٍ الضغط…", "Compressing…"], ["أُنشئ الملف \u2068" + base(f) + ".zip\u2069.", "Created " + base(f) + ".zip."], function () { add([[base(f) + ".zip", "archive", [[f.name, f.kind, f.inside]]]]); });
    else if (what === "here") work(f, ["جارٍ الاستخراج…", "Extracting…"], ["استُخرجت الملفات بجانب الأرشيف.", "Extracted beside the archive."], function () { add(f.inside); });
    else work(f, ["جارٍ الاستخراج…", "Extracting…"], ["استُخرج إلى المجلد «" + n + "».", 'Extracted to the folder "' + n + '".'], function () { add([[base(f), "folder"]]); });
  }

  function unpeek() {
    var p = box.querySelector(".peek");
    if (!p) return;
    p.remove(); tell(begin); box.querySelector('[data-file="' + back + '"]').focus({ preventScroll: true });
  }

  draw(); tell(begin);
  box.addEventListener("contextmenu", function (e) {
    var b = e.target.closest("[data-file]");
    e.preventDefault();
    if (b) menu(+b.dataset.file, e.clientX || null, e.clientY); else shut();
  });
  box.addEventListener("click", function (e) {
    var b = e.target.closest("button");
    if (!b) return shut();
    if (b.dataset.file) { if (+b.dataset.file === open) shut(true); else menu(+b.dataset.file); }
    else if (b.dataset.do) act(b.dataset.do);
    else if ("shut" in b.dataset) unpeek();
    else if ("again" in b.dataset) { files = start.slice(); draw(); tell(begin); box.querySelector("[data-file]").focus({ preventScroll: true }); }
  });
  box.addEventListener("keydown", function (e) {
    if (e.key === "Tab" && box.querySelector(".peek")) { e.preventDefault(); return; }
    var all = [].slice.call(box.querySelectorAll(".menu button")), n = all.indexOf(document.activeElement);
    if (n < 0) return;
    var to = { ArrowDown: n + 1, ArrowUp: n - 1 + all.length, Home: 0, End: all.length - 1 }[e.key];
    if (to != null) { e.preventDefault(); all[to % all.length].focus(); }
    else if (e.key === "Tab") shut(true);
  });
  document.addEventListener("keydown", function (e) { if (box && e.key === "Escape") { if (open >= 0) shut(true); unpeek(); } });
  document.addEventListener("click", function (e) { if (box && open >= 0 && !box.contains(e.target)) shut(); });
})();

// Writes the website: docs/index.html in Arabic, docs/en/index.html in English, and the site map.
// The words are in texts.js. Run: node scripts/site/build.js
"use strict";
const fs = require("fs"), path = require("path"), A = require("./texts.js");
const docs = path.join(__dirname, "../../docs"), repo = "https://github.com/" + A.repo;
const download = repo + "/releases/latest/download/" + A.setup;
const esc = s => String(s).replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

function page(ar) {
  const t = pair => esc(pair[ar ? 0 : 1]), at = ar ? "" : "../", lang = ar ? "ar" : "en", here = A.site + (ar ? "" : "en/");
  const pic = p => at + p.replace("{lang}", lang);
  const section = (id, title, body) => `<section id="${id}"><h2>${t(title)}</h2>${body}</section>`;
  const cell = v => v === true ? `<td><span class="yes" role="img" aria-label="${t(["نعم", "Yes"])}"></span></td>`
    : v === false ? `<td><span class="no" role="img" aria-label="${t(["لا", "No"])}">–</span></td>` : `<td>${t(v)}</td>`;
  const send = `<button class="btn main send" data-send data-done="${t(["نُسخ الرابط", "Link copied"])}">${t(["أرسل الرابط إلى حاسوبك", "Send the link to your computer"])}</button>`;
  const get = `<a class="btn main get" href="${download}">${t(["نزّل لويندوز", "Download for Windows"])}</a>`;
  const stars = Array.from({ length: 60 }, (_, i) => `<i style="left:${(i * 61.8 % 100).toFixed(1)}%;top:${(i * 37.3 % 70).toFixed(1)}%;opacity:${(0.25 + (i % 5) / 10).toFixed(2)}"></i>`).join("");
  const first = A.tour.items[0];
  const facts = { "@context": "https://schema.org", "@type": "SoftwareApplication", name: A.name, description: A.about[ar ? 0 : 1], url: here,
    operatingSystem: "Windows 10, Windows 11", applicationCategory: "UtilitiesApplication", inLanguage: ["ar", "en"], downloadUrl: download,
    license: repo + "/blob/main/LICENSE", image: A.site + `page/share-${lang}.png`, offers: { "@type": "Offer", price: "0", priceCurrency: "USD" } };

  return `<!doctype html>
<html lang="${lang}" dir="${ar ? "rtl" : "ltr"}" data-theme="dark">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${t(A.title)}</title>
<meta name="description" content="${t(A.about)}">
<link rel="canonical" href="${here}">
<link rel="alternate" hreflang="ar" href="${A.site}">
<link rel="alternate" hreflang="en" href="${A.site}en/">
<link rel="alternate" hreflang="x-default" href="${A.site}en/">
<meta property="og:type" content="website">
<meta property="og:site_name" content="${esc(A.name)}">
<meta property="og:url" content="${here}">
<meta property="og:locale" content="${ar ? "ar_AR" : "en_US"}">
<meta property="og:title" content="${t(A.title)}">
<meta property="og:description" content="${t(A.about)}">
<meta property="og:image" content="${A.site}page/share-${lang}.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta name="twitter:card" content="summary_large_image">
<link rel="icon" href="${at}page/icon.png">
<script>try { document.documentElement.dataset.theme = localStorage.getItem("theme") || "dark"; } catch (e) { }
if (/Android|iPhone|iPad|iPod|Mobile/.test(navigator.userAgent)) document.documentElement.className = "phone";</script>
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Alexandria:wght@700&family=Readex+Pro:wght@400;500;600;700&display=swap">
<link rel="stylesheet" href="${at}page/style.css">
<script type="application/ld+json">${JSON.stringify(facts).replace(/</g, "\\u003c")}</script>
</head>
<body>
<div class="sky" aria-hidden="true">${stars}<svg viewBox="0 0 1440 220" preserveAspectRatio="none"><path class="h1" d="M0 90C180 40 330 60 520 100s330 30 520-20 300-30 400 10V220H0z"/><path class="h2" d="M0 140c200-40 380 20 600 20s320-60 540-50 220 40 300 30v80H0z"/><path class="h3" d="M0 185c240-30 420 25 720 10s420-35 720-15v40H0z"/></svg></div>
<header><a class="brand" href="#top"><img src="${at}page/icon.png" alt=""><span>${esc(A.name)}</span></a>
<nav><a href="#try">${t(["جرّبه", "Try it"])}</a><a href="#tour">${t(["الجولة", "Tour"])}</a><a href="#formats">${t(["الصيغ", "Formats"])}</a><a href="#faq">${t(A.faq.title)}</a><a href="${repo}">GitHub</a></nav>
<button class="small" id="theme" aria-label="${t(["غامق أو فاتح", "Dark or light"])}">☀</button>
<a class="small" id="lang" lang="${ar ? "en" : "ar"}" href="${ar ? "en/" : "../"}">${ar ? "English" : "العربية"}</a></header>
<main id="top">
<div class="hero"><p class="mark"><img src="${at}page/icon.png" alt=""><span>${esc(A.name)}</span></p>
<h1>${t(A.headline)}</h1>
<p class="intro">${t(A.intro)}</p>
<p class="actions">${send}${get}<a class="btn" href="${repo}">${t(["الكود على GitHub", "Source on GitHub"])}</a></p>
<p class="meta">${t(["النسخة", "Version"])} <b id="version" data-repo="${A.repo}">${esc(A.version)}</b> · ${t(A.free)}<br>${t(A.needs)}<br>${t(A.warning[0])} <a href="#honest">${t(A.warning[1])}</a></p>
<a class="full" href="${pic(A.shot)}"><img class="window" src="${pic(A.shot)}" alt="${esc(A.name)}" width="1141" height="718"></a></div>
${section("try", A.tryIt.title, `<p class="lead">${t(A.tryIt.note)}</p><div class="desk"><div class="files"></div><p class="said" role="status"></p><button class="small" data-again hidden>${t(["ابدأ من جديد", "Start again"])}</button></div>`)}
${section("facts", A.factsTitle, `<ul class="facts">${A.facts.map(f => `<li><p class="count"><b>${esc(f[0])}</b> <span>${t(f[1])}</span></p><p>${t(f[2])}</p>${f[3].length ? `<ul class="chips">${f[3].map(c => `<li dir="ltr">${esc(c)}</li>`).join("")}</ul>` : ""}</li>`).join("")}</ul>`)}
${section("tour", A.tour.title, `<div class="tour"><div class="tabs" role="tablist">${A.tour.items.map((it, i) => `<button role="tab" aria-selected="${!i}" data-say="${t(it[1])}" data-pic="${pic(it[2])}">${t(it[0])}</button>`).join("")}</div><figure><figcaption id="said">${t(first[1])}</figcaption><a class="full" id="whole" href="${pic(first[2])}"><img id="shown" loading="lazy" src="${pic(first[2])}" alt="${t(first[0])}" width="1141" height="718"></a></figure></div>`)}
${section("formats", A.formats.title, `<div class="wide"><table><thead><tr>${A.formats.head.map(h => `<th scope="col">${t(h)}</th>`).join("")}</tr></thead><tbody>${A.formats.rows.map(r => `<tr><th scope="row"><bdi dir="ltr">${esc(r[0])}</bdi></th>${r.slice(1).map(cell).join("")}</tr>`).join("")}</tbody></table></div><p class="under">${t(A.formats.note)}</p>`)}
${section("also", A.cards.title, `<ul class="cards">${A.cards.items.map(c => `<li><h3>${t(c[0])}</h3><p>${t(c[1])}</p></li>`).join("")}</ul>`)}
${section("honest", A.honest.title, `<ul class="honest">${A.honest.items.map(h => `<li>${t(h)}</li>`).join("")}</ul>`)}
${section("faq", A.faq.title, A.faq.items.map(q => `<details><summary>${t(q[0])}</summary><p>${t(q[1])}</p></details>`).join(""))}
<div class="last actions">${send}${get}</div>
</main>
<footer><span class="flix"><img src="${at}page/flix.png" alt=""> FLIX</span><a href="${repo}/issues">${t(["مشكلة أو فكرة؟", "A problem or an idea?"])}</a><a href="${repo}/blob/main/LICENSE">GPL-3.0</a></footer>
<script src="${at}page/try.js"></script>
<script src="${at}page/page.js"></script>
</body>
</html>
`;
}

fs.mkdirSync(path.join(docs, "en"), { recursive: true });
fs.writeFileSync(path.join(docs, "index.html"), page(true));
fs.writeFileSync(path.join(docs, "en/index.html"), page(false));
const both = `<xhtml:link rel="alternate" hreflang="ar" href="${A.site}"/><xhtml:link rel="alternate" hreflang="en" href="${A.site}en/"/>`;
fs.writeFileSync(path.join(docs, "sitemap.xml"), `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">
<url><loc>${A.site}</loc>${both}</url>
<url><loc>${A.site}en/</loc>${both}</url>
</urlset>
`);

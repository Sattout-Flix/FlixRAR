// Everything the website says. Every text is [Arabic, English]; {lang} in a picture path becomes ar or en.
// After a change: node scripts/site/build.js
module.exports = {
  name: "FlixRAR",
  repo: "Sattout-Flix/FlixRAR",
  setup: "FlixRAR-windows-x64-setup.exe",
  version: "1.1.3",                       // shown until GitHub answers with the newest one
  accent: "#FF7A00",
  site: "https://sattout-flix.github.io/FlixRAR/",
  title: ["FlixRAR: برنامج فتح ملفات RAR وZIP وفك الضغط مجانًا", "FlixRAR: free RAR, ZIP and 7Z opener for Windows"],
  about: ["برنامج مجاني بالعربية لفتح ملفات RAR وZIP و7Z وISO وضغط الملفات على ويندوز 10 و11. بلا إعلانات ولا حساب.", "Open RAR, ZIP, 7Z and ISO files and compress yours on Windows 10 and 11. Free, open source, no ads, no account."],
  headline: ["افتح ملفات RAR وZIP واضغط ملفاتك، مجانًا", "Open RAR and ZIP files, and zip your own. Free."],
  intro: ["يفتح 21 صيغة، منها 7Z وISO، مباشرة من قائمة الزر الأيمن. بلا إعلانات ولا نوافذ مزعجة.", "Opens 21 formats, including 7Z and ISO, right from the right\u2011click menu. No ads, no nagging."],
  free: ["مجاني ومفتوح المصدر (GPL)", "Free and open source (GPL)"],
  needs: ["ويندوز 10 و11 (64 بت) · حوالي 19 ميغابايت", "Windows 10 and 11 (64-bit) · about 19 MB"],
  warning: [["قد يظهر تنبيه من ويندوز عند التثبيت.", "Windows may show a warning during setup."], ["لماذا؟", "Why?"]],
  shot: "readme/{lang}/archive.png",
  tryIt: {
    title: ["جرّبه هنا", "Try it here"],
    note: ["اضغط على أي ملف، بالزر الأيمن أو باللمس. هذا مثال داخل الصفحة ولا يلمس ملفاتك.", "Right-click or tap any file. This is only an example; your files are not touched."]
  },
  factsTitle: ["باختصار", "At a glance"],
  facts: [                                // [number, title, one line, chips]
    ["21", ["صيغة يفتحها", "formats it opens"], ["والأرشيف المقسّم إلى أجزاء يُفتح من أي جزء منه.", "An archive in parts opens from any one of them."],
      ["ZIP", "RAR", "7Z", "ISO", "TAR", "TAR.GZ", "TAR.XZ", "TAR.BZ2", "TAR.ZST", "TAR.LZ", "TAR.Z", "GZ", "XZ", "BZ2", "ZST", "LZ", "Z", "CAB", "ARJ", "LZH", "UUE"]],
    ["5", ["صيغ يضغط إليها", "formats it makes"], ["وRAR أيضًا إذا كان WinRAR على جهازك.", "And RAR too, when WinRAR is on your computer."], ["ZIP", "7Z", "TAR", "TAR.GZ", "TAR.ZST"]],
    ["ع En", ["بالعربية والإنجليزية", "Arabic and English"], ["بالغامق والفاتح.", "In dark and in light."], []],
    ["0", ["إعلانات، ولا حاجة لحساب", "ads, and no account needed"], ["لا يُجمع عنك شيء، وملفاتك تبقى على جهازك.", "Nothing about you is collected; your files stay on your computer."], []]
  ],
  tour: {
    title: ["جولة في البرنامج", "A look inside"],
    items: [
      [["داخل الأرشيف", "Inside an archive"], ["تصفّح الملفات وافتحها دون استخراج، وأضف إليها أو احذف منها أو اسحبها إلى أي مجلد.", "Browse and open files without extracting. Add to them, delete them, or drag them to any folder."], "readme/{lang}/archive.png"],
      [["تصفّح جهازك", "Your computer"], ["المجلدات والأقراص وما فيها من أرشيفات، من النافذة نفسها.", "Folders, drives and the archives in them, in the same window."], "readme/{lang}/browse.png"],
      [["أرشيف جديد", "New archive"], ["اختر الصيغة وقوة الضغط، وقسّمه إلى أجزاء أو أغلقه بكلمة مرور.", "Choose the format and compression, split it into parts, or lock it with a password."], "readme/{lang}/create.png"],
      [["التفاصيل", "Details"], ["كم وفّر الضغط، والتعليق على الأرشيف، وهل فيه سجل استعادة.", "How much was saved, the archive's comment, and whether it has a recovery record."], "readme/{lang}/details.png"],
      [["كل شيء باختيارك", "Your choice"], ["كل نوع ملف يفتحه، وكل سطر في قائمة الزر الأيمن، له مفتاح.", "Every file type it opens and every line of the right-click menu has a switch."], "readme/{lang}/integration.png"]
    ]
  },
  formats: {
    title: ["ماذا يفعل بكل صيغة", "What it does with each format"],
    head: [["الصيغة", "Format"], ["فتح", "Open"], ["إنشاء", "Create"], ["كلمة مرور", "Password"]],
    rows: [                               // true, false or a text
      ["ZIP · ZIPX", true, true, ["إنشاء وفتح", "Create and open"]],
      ["7Z", true, true, ["إنشاء وفتح", "Create and open"]],
      ["RAR", true, ["مع WinRAR", "With WinRAR"], ["فتح", "Open"]],
      ["TAR · TAR.GZ · TAR.ZST", true, true, false],
      ["TAR.XZ · TAR.BZ2 · CAB", true, false, false],
      ["GZ · XZ · BZ2 · ZST", true, false, false],
      ["ARJ · LZH · UUE · LZ · Z", true, false, false],
      ["ISO", true, false, false]
    ],
    note: ["صيغة ZIPX للفتح فقط.", "ZIPX is for opening only."]
  },
  cards: {
    title: ["وأيضًا", "Also in the box"],
    items: [
      [["استخراج ذكي", "Smart extract"], ["ينشئ مجلدًا عند الحاجة فقط، فلا تتبعثر ملفاتك.", "Makes a folder only when one is needed, so files don't scatter."]],
      [["ملفاتك لا تُستبدل فجأة", "Nothing replaced by surprise"], ["يسألك أولًا، وإن كان الأرشيف تالفًا بقي ملفك القديم كما هو.", "It asks first, and if the archive is damaged your old file stays as it was."]],
      [["فحص الفيروسات", "Virus scan"], ["يفحص الأرشيف عبر Microsoft Defender الموجود في جهازك.", "Checks an archive with the Microsoft Defender on your computer."]],
      [["حماية من الأرشيفات الخبيثة", "Guards against bad archives"], ["يمنع الملفات التي تحاول الخروج من مجلدها، وينبّهك إلى القنابل المضغوطة.", "Stops files that try to leave their folder, and warns about zip bombs."]]
    ]
  },
  honest: {
    title: ["قبل أن تنزّله", "Before you download"],
    items: [
      ["إنشاء ملفات RAR يحتاج إلى WinRAR على جهازك، لأن الصيغة مملوكة لشركتها. فتحها لا يحتاج إلى شيء.", "Making RAR files needs WinRAR on your computer, because the format belongs to its company. Opening them needs nothing."],
      ["قد يقول ويندوز إنه لا يعرف ملف التثبيت، لأنه غير موقّع بشهادة مدفوعة. نزّله من هنا أو من GitHub فقط، وتجد بصمته في الملف SHA256SUMS.txt في صفحة الإصدار. وللمتابعة اضغط More info ثم Run anyway.", "Windows may say it does not know the setup, because it is not signed with a paid certificate. Download it only here or from GitHub; its SHA-256 is in SHA256SUMS.txt on the release page. To go on: More info, then Run anyway."],
      ["زر التحديث لا يعمل في النسخة 1.1.1 وما قبلها. نزّل الجديدة من هنا مرة واحدة فوق القديمة.", "The update button does not work in version 1.1.1 and older. Download the new one here once, over the old one."]
    ]
  },
  faq: {
    title: ["أسئلة", "Questions"],
    items: [
      [["كيف أفتح ملف RAR؟", "How do I open a RAR file?"], ["ثبّت FlixRAR، ثم اضغط على الملف بالزر الأيمن واختر «فتح باستخدام FlixRAR». لا تحتاج إلى WinRAR.", "Install FlixRAR, then right\u2011click the file and choose Open with FlixRAR. You don't need WinRAR."]],
      [["أين أجد القائمة في ويندوز 11؟", "Where is the menu in Windows 11?"], ["في القائمة الأولى إذا وافقت على صلاحية المسؤول أثناء التثبيت، وإلا فضمن «إظهار خيارات أخرى».", "In the first menu if you allowed administrator rights during setup, otherwise under Show more options."]],
      [["عندي أرشيف من عدة أجزاء، ماذا أفعل؟", "My archive comes in parts. What do I do?"], ["ضع الأجزاء في مجلد واحد وافتح أي جزء منها، والباقي يُقرأ وحده.", "Keep the parts in one folder and open any of them; the rest are read by themselves."]],
      [["هل أحتاج إلى حذف WinRAR؟", "Do I need to remove WinRAR?"], ["لا، يعملان معًا. ووجوده يسمح لـ FlixRAR بإنشاء ملفات RAR.", "No, they work side by side. With it there, FlixRAR can also make RAR files."]],
      [["هل يرسل شيئًا من جهازي؟", "Does it send anything from my computer?"], ["لا. يتصل بالإنترنت ليسأل GitHub عن نسخة جديدة وينزّلها إذا طلبت.", "No. It goes online to ask GitHub for a new version, and to download it if you say so."]]
    ]
  }
};

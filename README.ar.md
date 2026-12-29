[English](README.md) · **العربية**

<div dir="rtl">

<p align="center"><img src="docs/readme/ar/cover.png" alt="نافذة FlixRAR وفيها أرشيف مفتوح" width="860"></p>

<h1 align="center">FlixRAR</h1>
<p align="center"><b>ملفاتك المضغوطة، ببساطة.</b><br>يفتح الأرشيفات وأقراص ISO ويضغط ملفاتك، ومن الزر الأيمن مباشرة.</p>

<div align="center">

| 21 صيغة | ويندوز 10 و11 | AES-256 | بلا إعلانات |
|:---:|:---:|:---:|:---:|
| ZIP وRAR و7Z وISO وغيرها | قوائم للزر الأيمن في الاثنين | أرشيفات ZIP و7Z بكلمة سر | ولا حساب، ولا جمع بيانات |

[![Version](https://img.shields.io/github/v/release/Sattout-Flix/FlixRAR?style=for-the-badge&label=Version&color=ff7a00&labelColor=11141c)](https://github.com/Sattout-Flix/FlixRAR/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Sattout-Flix/FlixRAR/total?style=for-the-badge&label=Downloads&color=ff7a00&labelColor=11141c)](https://github.com/Sattout-Flix/FlixRAR/releases)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-ff7a00?style=for-the-badge&labelColor=11141c)
[![License](https://img.shields.io/badge/License-GPL--3.0-ff7a00?style=for-the-badge&labelColor=11141c)](LICENSE)

### [⬇ نزّل FlixRAR-windows-x64-setup.exe](https://github.com/Sattout-Flix/FlixRAR/releases/latest/download/FlixRAR-windows-x64-setup.exe)

[🌐 موقع FlixRAR](https://sattout-flix.github.io/FlixRAR/)

[الزر الأيمن](#من-الزر-الأيمن) · [الصيغ](#الصيغ) · [ما يفعله](#ما-يفعله) · [التثبيت](#التثبيت) · [الخصوصية](#الخصوصية) · [البناء](#ابنه-بنفسك)

</div>

> **مهم:** نزّل FlixRAR من صفحة [الإصدارات](https://github.com/Sattout-Flix/FlixRAR/releases) هنا فقط. ملف التثبيت غير موقّع بشهادة مدفوعة، فقد يقول SmartScreen إنه لا يعرفه: اضغط *More info* ثم *Run anyway*.

## من الزر الأيمن

**على أي ملف أو مجلد:**

- *إضافة إلى أرشيف…*
- *إضافة إلى «الاسم.zip»*
- *ضغط إلى «الاسم.zip» وإرساله بالبريد*
- *ضغط وإرسال بالبريد…*

وعلى الأرشيفات تظهر أوامر الاستخراج والفحص أيضًا. وإذا **سحبت** ملفًا بالزر الأيمن وأفلتّه في مجلد، تجد أوامر FlixRAR في القائمة نفسها.

في ويندوز 11 يضيف المثبّت FlixRAR إلى القائمة الرئيسية، ويطلب لذلك صلاحية المسؤول مرة واحدة. وإن رفضت، تجده ضمن *إظهار خيارات أخرى*.

## الصيغ

| الصيغة | فتح واستخراج | إنشاء | كلمة سر |
|---|:---:|:---:|:---:|
| ZIP وZIPX | نعم | نعم | إنشاء وفتح |
| 7Z | نعم | نعم | إنشاء وفتح |
| RAR | نعم | بوجود WinRAR فقط | فتح |
| TAR وTAR.GZ وTAR.ZST | نعم | نعم | |
| TAR.XZ وTAR.BZ2 وCAB | نعم | لا | |
| GZ وZST وXZ وBZ2 | نعم | لا | |
| ARJ وLZH وUUE وLZ وTAR.LZ وZ وTAR.Z | نعم | لا | |
| ISO ‏(UDF وJoliet وISO 9660) | نعم | لا | |

صيغة RAR مملوكة لشركتها، ولا يستطيع FlixRAR إنشاءها وحده. إذا كان WinRAR مثبّتًا فسيجد FlixRAR ملف `Rar.exe` وحده، ويمكنه عندها أيضًا إضافة سجل استعادة، وإنشاء ملفات تفك نفسها، وإصلاح أرشيفات RAR التالفة.

## ما يفعله

- **يفتح أرشيفاتك** بالضغط مرتين وتأخذ أيقونته، ولذلك زر في التثبيت وفي *الإعدادات*.
- **كل شيء باختيارك** من *الإعدادات*: كل نوع ملف يفتحه، وكل سطر في قائمة الزر الأيمن، والاختصارات، والصيغة والضغط والمجلدات المعتادة.
- **تصفّح جهازك** من النافذة نفسها: المجلدات والأقراص وما فيها من أرشيفات.
- **فتح الملف من الداخل** دون استخراجه، مع معاينة النصوص والصور بجانب القائمة.
- **تعديل الأرشيف**: أضف ملفات إليه أو أعد تسميتها أو احذفها، أو حوّله إلى صيغة أخرى.
- **المعلومات والتعليق**: اقرأ تعليق الأرشيف أو اكتبه، واعرف حجمه وأجزاءه وحمايته.
- **فحص الفيروسات** عبر Microsoft Defender الموجود في جهازك، مع أنواع ملفات تختار ألا تُستخرج.
- **استخراج ذكي**: ينشئ مجلدًا عند الحاجة فقط.
- **لا يستبدل ملفاتك دون سؤال**، ولا يستبدلها إلا بملف مكتمل: إن ألغيت أو كان الأرشيف تالفًا بقي ملفك القديم كما هو.
- **عرض الصور** من داخل الأرشيف دون استخراجه.
- **أقراص ISO**: تصفّحها واستخرج منها، أو حمّلها كقرص في ويندوز.
- **السحب والإفلات**: اسحب الملفات من الأرشيف إلى أي مجلد، أو أفلتها فيه لإضافتها.
- **تقسيم الأرشيف** إلى أجزاء، وفتحه من أي جزء منه: ‏`.part1.rar` و‏`.r00` و‏`.001` و‏`.z01`.
- **حماية**: يمنع المسارات الخبيثة، وينبّهك إلى القنابل المضغوطة والأسماء المموّهة.

<p align="center"><img src="docs/readme/ar/light.png" alt="الشكل الفاتح" width="860"></p>
<p align="center"><img src="docs/readme/ar/start.png" alt="تصفّح مجلد" width="860"></p>

## التثبيت

1. نزّل [ملف التثبيت](https://github.com/Sattout-Flix/FlixRAR/releases/latest/download/FlixRAR-windows-x64-setup.exe) وافتحه.
2. اختر اللغة والمجلد ثم ثبّت.

يبحث FlixRAR عن النسخ الجديدة من هذا المستودع، ويمكنك التحديث من صفحة *الإعدادات*.

## الخصوصية

لا حساب ولا إعلانات ولا يُجمع عنك شيء. لا يتصل بالإنترنت إلا بـ github.com للبحث عن التحديثات وتنزيلها.

## ابنه بنفسك

تحتاج إلى Rust و[NSIS](https://nsis.sourceforge.io) وWindows SDK.

```powershell
cargo build --release -p flixrar-cli -p flixrar-shell
cargo build --release --manifest-path crates/flixrar-ui/Cargo.toml
./scripts/build-shell-package.ps1
./scripts/build-setup.ps1
```

## شكر

بعض الأجزاء برخصة MIT ‏([LICENSE-MIT](LICENSE-MIT)). والخط Archivo من [Omnibus-Type](https://github.com/Omnibus-Type/Archivo) ‏(OFL-1.1). واستخراج RAR بمكتبة UnRAR.

شيء لا يعمل أو عندك فكرة؟ [أخبرنا](https://github.com/Sattout-Flix/FlixRAR/issues).

## الرخصة

[GPL-3.0](LICENSE)، مع الإذن المذكور في [NOTICE](NOTICE.md) بربط مكتبة UnRAR. لا علاقة لـ FlixRAR بشركة WinRAR أو مايكروسوفت.

</div>

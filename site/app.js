(function () {
  var dictMap = window.JMD_I18N || {};

  function setLang(lang) {
    var dict = dictMap[lang] || dictMap.en || {};
    document.documentElement.lang = lang;
    document.querySelectorAll("[data-i18n]").forEach(function (el) {
      var key = el.getAttribute("data-i18n");
      if (dict[key]) el.textContent = dict[key];
    });
    document.querySelectorAll(".lang-btn").forEach(function (btn) {
      btn.setAttribute("aria-pressed", btn.getAttribute("data-lang") === lang ? "true" : "false");
    });

    var hashes = {
      en: { win: "windows-1011-rust-host", linux: "linux-rust-host", android: "android-kotlin--jetpack-compose-client" },
      es: { win: "windows-1011-host-en-rust", linux: "linux-host-en-rust", android: "android-cliente-kotlin--jetpack-compose" }
    };
    var setupBase = "https://github.com/Jaludex/jmultidisplay/blob/main/docs/" + lang + "/setup.md";
    document.querySelectorAll(".doc-setup").forEach(function (a) {
      var sec = a.getAttribute("data-section");
      var h = (hashes[lang] && hashes[lang][sec]) || "";
      a.setAttribute("href", h ? setupBase + "#" + h : setupBase);
    });

    var readme = document.querySelector(".doc-readme");
    if (readme) {
      readme.setAttribute("href", "https://github.com/Jaludex/jmultidisplay/blob/main/" + (lang === "es" ? "README.es.md" : "README.md"));
    }
    var proto = document.querySelector(".doc-proto");
    if (proto) {
      proto.setAttribute("href", "https://github.com/Jaludex/jmultidisplay/blob/main/docs/" + lang + "/protocol.md");
    }
  }

  document.querySelectorAll(".lang-btn").forEach(function (btn) {
    btn.addEventListener("click", function () {
      setLang(btn.getAttribute("data-lang"));
    });
  });

  var tabs = Array.from(document.querySelectorAll('[role="tab"]'));
  function activateTab(tab) {
    tabs.forEach(function (t) {
      var sel = t === tab;
      t.setAttribute("aria-selected", sel ? "true" : "false");
      t.setAttribute("tabindex", sel ? "0" : "-1");
      var panel = document.getElementById(t.getAttribute("aria-controls"));
      if (panel) panel.hidden = !sel;
    });
  }
  tabs.forEach(function (t, idx) {
    t.addEventListener("click", function () { activateTab(t); });
    t.addEventListener("keydown", function (e) {
      if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
        var next = tabs[(idx + (e.key === "ArrowRight" ? 1 : -1) + tabs.length) % tabs.length];
        next.focus();
        activateTab(next);
      }
    });
  });

  var stage = document.getElementById("desktop-stage");
  var monFrame = document.getElementById("monitor-frame");
  var phoneFrame = document.getElementById("phone-frame");
  var monScreen = document.getElementById("monitor-screen");
  var phoneScreen = document.getElementById("phone-screen");
  var bridgeDot = document.getElementById("bridge-dot");
  var reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  var finePointer = window.matchMedia("(pointer: fine)").matches;

  if (stage && finePointer && !reducedMotion) {
    stage.addEventListener("pointermove", function (e) {
      var sr = stage.getBoundingClientRect();
      var mr = monScreen.getBoundingClientRect();
      var pr = phoneScreen.getBoundingClientRect();

      monScreen.style.setProperty("--lx", (e.clientX - mr.left) + "px");
      monScreen.style.setProperty("--ly", (e.clientY - mr.top) + "px");
      monScreen.style.setProperty("--glow", "1");

      phoneScreen.style.setProperty("--lx", (e.clientX - pr.left) + "px");
      phoneScreen.style.setProperty("--ly", (e.clientY - pr.top) + "px");
      phoneScreen.style.setProperty("--glow", "1");

      var pct = Math.max(8, Math.min(92, ((e.clientX - sr.left) / sr.width) * 100));
      if (bridgeDot) bridgeDot.style.setProperty("--bridge-x", pct + "%");

      var onPhone = e.clientX >= pr.left - 18;
      monFrame.classList.toggle("is-active", !onPhone);
      phoneFrame.classList.toggle("is-active", onPhone);
    });

    stage.addEventListener("pointerleave", function () {
      monScreen.style.setProperty("--glow", "0");
      phoneScreen.style.setProperty("--glow", "0");
      monFrame.classList.add("is-active");
      phoneFrame.classList.remove("is-active");
      if (bridgeDot) bridgeDot.style.setProperty("--bridge-x", "12%");
    });
  }

  // Default OS-aware direct download on hero CTA, then auto-update all links from GitHub Releases API
  var ua = navigator.userAgent || "";
  var heroCta = document.querySelector('[data-asset="auto"]');
  if (heroCta) {
    var fallbackKey = /Android/i.test(ua) ? "android-apk" : (/Windows/i.test(ua) ? "win-msi" : (/Linux/i.test(ua) ? "linux-rpm" : null));
    var fallbackEl = fallbackKey ? document.querySelector('[data-asset="' + fallbackKey + '"]') : null;
    if (fallbackEl) {
      heroCta.setAttribute("href", fallbackEl.getAttribute("href"));
      heroCta.setAttribute("download", "");
    }
  }

  if (typeof fetch === "function") {
    fetch("https://api.github.com/repos/Jaludex/jmultidisplay/releases/latest", {
      headers: { Accept: "application/vnd.github+json" }
    })
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (rel) {
        if (!rel || !Array.isArray(rel.assets)) return;
        var find = function (re) {
          var hit = rel.assets.find(function (a) { return re.test(a.name || ""); });
          return hit ? hit.browser_download_url : null;
        };
        var map = {
          "win-msi": find(/\.msi$/i),
          "win-zip": find(/-portable\.zip$/i),
          "linux-rpm": find(/\.rpm$/i),
          "linux-tar": find(/-portable\.tar\.gz$/i),
          "android-apk": find(/\.apk$/i)
        };
        if (/Android/i.test(ua) && map["android-apk"]) map.auto = map["android-apk"];
        else if (/Windows/i.test(ua) && map["win-msi"]) map.auto = map["win-msi"];
        else if (/Linux/i.test(ua) && map["linux-rpm"]) map.auto = map["linux-rpm"];

        document.querySelectorAll("[data-asset]").forEach(function (a) {
          var url = map[a.getAttribute("data-asset")];
          if (url) {
            a.setAttribute("href", url);
            a.setAttribute("download", "");
          }
        });
      })
      .catch(function () {});
  }

  var initialLang = (navigator.language || "en").toLowerCase().startsWith("es") ? "es" : "en";
  setLang(initialLang);
})();

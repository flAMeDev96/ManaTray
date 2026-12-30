// Panel text in German and English.
//
// Rust decides which language applies (setting + system language) and sends it
// with every snapshot (`snapshot.lang`). Until the first snapshot arrives, we
// guess from the browser language.
//
// Static text in HTML carries an attribute with its key:
//   data-i18n="key"          -> text content
//   data-i18n-html="key"     -> content with <code>/<em> (our own text only!)
//   data-i18n-label="key"    -> title + aria-label (icon buttons with tooltip)
//   data-i18n-aria="key"     -> aria-label only (for screen readers, no tooltip)
//   data-i18n-placeholder    -> placeholder for input fields
// Dynamic text is fetched by main.js via `manaI18n.t("key", { name: value })`.

(() => {
  const TEXTS = {
    de: {
      settings: "Einstellungen",
      "pin.off": "Anheften – Panel bleibt offen (oder an der Titelzeile verschieben)",
      "pin.on": "Angeheftet – klicken, um wieder am Tray aufzuklappen",
      refresh: "Jetzt aktualisieren",
      "section.appearance": "Darstellung",
      "theme.label": "Farbschema",
      "store.windows": "Windows Credential Manager",
      "store.macos": "macOS-Schlüsselbund",
      "store.linux": "Schlüsselbund des Desktops (Secret Service)",
      "theme.system": "Wie das System",
      "theme.system.windows": "Wie Taskleiste",
      "theme.light": "Hell",
      "theme.dark": "Dunkel",
      "section.view": "Ansicht",
      "view.normal": "Normal",
      "view.compact": "Kompakt",
      "compact.toggle": "Kompakte Ansicht",
      closeApp: "ManaTray beenden",
      "section.autostart": "Autostart",
      "autostart.label": "Beim Anmelden starten",
      "autostart.label.windows": "Mit Windows starten",
      "autostart.debug": "Nur in der installierten Version verfügbar.",
      "extra.label": "Extra-Nutzung",
      "extra.inUse": "Kontingent leer – läuft über Extra-Nutzung",
      "extra.blocked": "zurzeit nicht nutzbar (Limit erreicht)",
      "section.language": "Sprache",
      "language.auto": "Wie das System",
      "language.auto.windows": "Wie Windows",
      "section.order": "Reihenfolge",
      "order.hint": "Karten in der Hauptansicht mit gedrückter Maustaste an die gewünschte Stelle ziehen.",
      "order.reset": "Zurücksetzen",
      "section.logins": "Anmeldungen",
      "auth.claude.recommended":
        "Empfohlen: „Mit Claude Code anmelden“ startet die offizielle Anmeldung von Claude Code (<code>claude auth login</code>) – der Browser öffnet sich, ManaTray findet die Anmeldung danach automatisch.",
      "auth.claude.alternative":
        "Alternative: Wert des Cookies <code>sessionKey</code> von claude.ai hier eintragen (Browser: Entwicklertools → Speicher → Cookies). Wird im {store} gespeichert. claude.ai blockiert solche Abfragen aber oft (Cloudflare).",
      "auth.hf":
        "Unter huggingface.co → Settings → Access Tokens einen <em>Fine-grained</em> Token anlegen, nur mit dem Recht „Billing → Read billing usage and payment method status“. Wird im {store} gespeichert.",
      "auth.magnific":
        "Im Magnific-Dashboard unter API einen API-Key anlegen (ab einem bezahlten Abo enthalten). Die Abfrage der Credits kostet laut Magnific nichts. Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.copilot":
        "GitHub → Settings → Developer settings → Fine-grained tokens: Token mit der Kontoberechtigung „Plan“ (nur lesen) anlegen. Abo-Stufe in der Konfiguration im Abschnitt <code>[providers.copilot]</code> angeben: <code>plan = \"pro\"</code> (oder \"pro+\", \"max\"). Nur für selbst bezahlte Abos. Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.zai":
        "z.ai → API Keys → Personal Coding Plan: Key anlegen (Form <code>id.secret</code>). Für BigModel (China) in der Konfiguration <code>region = \"china\"</code> setzen. Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.minimax":
        "MiniMax-Plattform → Plan Details: den M-Plan-Key (<code>sk-cp-…</code>) kopieren, nicht den Pay-as-you-go-Key. Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.kimi":
        "Kimi-Code-Konsole: API-Key anlegen (nicht der Key von platform.moonshot.ai). Für internationale Konten in der Konfiguration <code>region = \"global\"</code> setzen. Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.mistral":
        "API-Key aus console.mistral.ai (API Keys) oder der Vibe-Key aus chat.mistral.ai → Code → Extensions. Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.elevenlabs":
        "ElevenLabs → Developers → API Keys: Key anlegen (Lesezugriff auf „User“ genügt). Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.deepl":
        "DeepL-Konto → API Keys: Key kopieren (Free-Keys enden auf <code>:fx</code>). Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.opencode":
        "OpenCode-Konsole → API-Keys: denselben Key eintragen, den du für OpenCode Go nutzt. Ist die OpenCode CLI mit Go angemeldet, findet ManaTray den Key meist selbst. Nur mit Go-Abo, die Gratis-Modelle haben kein Kontingent. Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.openrouter":
        "OpenRouter → Settings → Keys: Key anlegen (<code>sk-or-…</code>). Zeigt Key-Limit und Gratis-Anfragen; das Guthaben des Kontos nur mit einem Management-Key. Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.deepseek":
        "DeepSeek-Plattform → API Keys: Key anlegen. Zeigt das Guthaben des Kontos. Experimentell, noch ungetestet. Wird im {store} gespeichert.",
      "auth.apiKey": "API-Key",
      "keypage.open": "Key-Seite öffnen",
      "keypage.token": "Token erstellen (vorausgefüllt)",
      "login.claude": "Mit Claude Code anmelden",
      "login.start": "Anmelden",
      "login.again": "Neu anmelden",
      "login.running": "Anmeldung läuft – im Browser bestätigen …",
      "login.failed": "Anmeldung nicht abgeschlossen",
      "auth.save": "Speichern",
      "auth.clear": "Entfernen",
      "auth.saved": "gespeichert",
      "auth.notSaved": "nichts gespeichert",
      "providers.hint":
        "Anbieter ein- oder ausschalten: Tray-Menü → Konfiguration öffnen (<code>[providers.…] enabled</code>), danach App neu starten.",
      disclaimer:
        "ManaTray ist ein inoffizielles Open-Source-Projekt (GPL-3.0-or-later) und nicht mit Anthropic, Google, OpenAI oder den anderen genannten Anbietern verbunden. Namen und Marken gehören ihren Inhabern. Die abgefragten Schnittstellen sind teils inoffiziell und können sich jederzeit ändern.",
      version: "Version {version}",
      "state.pending": "wird geprüft …",
      "state.missing": "nicht angemeldet",
      "state.error": "Fehler – siehe Hauptansicht",
      "state.ok": "verbunden",
      "state.okSource": "verbunden · {source}",
      moveUp: "{name} nach oben",
      moveDown: "{name} nach unten",
      unknown: "unbekannt",
      "reset.due": "Reset fällig",
      "reset.days": "Reset in {d} T {h} Std",
      "reset.hours": "Reset in {h} Std {m} Min",
      "reset.minutes": "Reset in {m} Min",
      "reset.lessThanMinute": "Reset in < 1 Min",
      "short.due": "fällig",
      "short.days": "{d} T {h} Std",
      "short.hours": "{h}:{mm} Std",
      "short.minutes": "{m} Min",
      showingLast: "{error} – zeige letzte Werte",
      updated: "Aktualisiert {time}",
      loading: "Wird geladen …",
      interval: "Aktualisierung alle {minutes} Min.",
      configError: "Konfiguration fehlerhaft: {error}",
      noProviders: "Kein Anbieter aktiv. Konfiguration: {path}",
      noneSignedIn: "Noch kein Anbieter angemeldet.",
      openLogins: "Anmeldungen öffnen",
    },
    en: {
      settings: "Settings",
      "pin.off": "Pin – keep the panel open (or drag it by the title bar)",
      "pin.on": "Pinned – click to open it at the tray again",
      refresh: "Refresh now",
      "section.appearance": "Appearance",
      "theme.label": "Color scheme",
      "store.windows": "Windows Credential Manager",
      "store.macos": "macOS Keychain",
      "store.linux": "desktop keyring (Secret Service)",
      "theme.system": "Match system",
      "theme.system.windows": "Match taskbar",
      "theme.light": "Light",
      "theme.dark": "Dark",
      "section.view": "View",
      "view.normal": "Normal",
      "view.compact": "Compact",
      "compact.toggle": "Compact view",
      closeApp: "Quit ManaTray",
      "section.autostart": "Startup",
      "autostart.label": "Start at login",
      "autostart.label.windows": "Start with Windows",
      "autostart.debug": "Only available in the installed version.",
      "extra.label": "Extra usage",
      "extra.inUse": "Quota used up – running on extra usage",
      "extra.blocked": "not usable right now (limit reached)",
      "section.language": "Language",
      "language.auto": "System default",
      "section.order": "Order",
      "order.hint": "Drag cards in the main view to reorder them.",
      "order.reset": "Reset",
      "section.logins": "Sign-ins",
      "auth.claude.recommended":
        "Recommended: “Sign in with Claude Code” starts Claude Code's official sign-in (<code>claude auth login</code>) – your browser opens and ManaTray picks up the login automatically.",
      "auth.claude.alternative":
        "Alternative: enter the value of the <code>sessionKey</code> cookie from claude.ai here (browser: developer tools → storage → cookies). Stored in the {store}. claude.ai often blocks such requests, though (Cloudflare).",
      "auth.hf":
        "At huggingface.co → Settings → Access Tokens, create a <em>fine-grained</em> token with only the permission “Billing → Read billing usage and payment method status”. Stored in the {store}.",
      "auth.magnific":
        "Create an API key in the Magnific dashboard under API (included with a paid plan). According to Magnific, checking credits is free. Experimental, not yet tested. Stored in the {store}.",
      "auth.copilot":
        "GitHub → Settings → Developer settings → Fine-grained tokens: create a token with the account permission “Plan” (read-only). Set your plan in the configuration, in the <code>[providers.copilot]</code> section: <code>plan = \"pro\"</code> (or \"pro+\", \"max\"). Only for personally paid plans. Experimental, not yet tested. Stored in the {store}.",
      "auth.zai":
        "z.ai → API Keys → Personal Coding Plan: create a key (form <code>id.secret</code>). For BigModel (China), set <code>region = \"china\"</code> in the configuration. Experimental, not yet tested. Stored in the {store}.",
      "auth.minimax":
        "MiniMax platform → Plan Details: copy the M Plan key (<code>sk-cp-…</code>), not the pay-as-you-go key. Experimental, not yet tested. Stored in the {store}.",
      "auth.kimi":
        "Kimi Code console: create an API key (not the key from platform.moonshot.ai). For international accounts, set <code>region = \"global\"</code> in the configuration. Experimental, not yet tested. Stored in the {store}.",
      "auth.mistral":
        "API key from console.mistral.ai (API Keys) or the Vibe key from chat.mistral.ai → Code → Extensions. Experimental, not yet tested. Stored in the {store}.",
      "auth.elevenlabs":
        "ElevenLabs → Developers → API Keys: create a key (read access to “User” is enough). Experimental, not yet tested. Stored in the {store}.",
      "auth.deepl":
        "DeepL account → API Keys: copy your key (free keys end in <code>:fx</code>). Experimental, not yet tested. Stored in the {store}.",
      "auth.opencode":
        "OpenCode console → API keys: enter the same key you use for OpenCode Go. If the OpenCode CLI is signed in to Go, ManaTray usually finds the key itself. Only with a Go subscription, the free models have no quota. Experimental, not yet tested. Stored in the {store}.",
      "auth.openrouter":
        "OpenRouter → Settings → Keys: create a key (<code>sk-or-…</code>). Shows the key limit and free requests; the account balance only with a management key. Experimental, not yet tested. Stored in the {store}.",
      "auth.deepseek":
        "DeepSeek platform → API keys: create a key. Shows the account balance. Experimental, not yet tested. Stored in the {store}.",
      "auth.apiKey": "API key",
      "keypage.open": "Open key page",
      "keypage.token": "Create token (pre-filled)",
      "login.claude": "Sign in with Claude Code",
      "login.start": "Sign in",
      "login.again": "Sign in again",
      "login.running": "Signing in – confirm in your browser …",
      "login.failed": "Sign-in not completed",
      "auth.save": "Save",
      "auth.clear": "Remove",
      "auth.saved": "saved",
      "auth.notSaved": "not saved",
      "providers.hint":
        "Enable or disable providers: tray menu → Open configuration (<code>[providers.…] enabled</code>), then restart the app.",
      disclaimer:
        "ManaTray is an unofficial open-source project (GPL-3.0-or-later) and is not affiliated with Anthropic, Google, OpenAI or any of the other providers shown. Names and trademarks belong to their owners. Some of the interfaces used are unofficial and may change at any time.",
      version: "Version {version}",
      "state.pending": "checking …",
      "state.missing": "not signed in",
      "state.error": "Error – see main view",
      "state.ok": "connected",
      "state.okSource": "connected · {source}",
      moveUp: "Move {name} up",
      moveDown: "Move {name} down",
      unknown: "unknown",
      "reset.due": "Reset due",
      "reset.days": "Reset in {d} d {h} h",
      "reset.hours": "Reset in {h} h {m} min",
      "reset.minutes": "Reset in {m} min",
      "reset.lessThanMinute": "Reset in < 1 min",
      "short.due": "due",
      "short.days": "{d} d {h} h",
      "short.hours": "{h}:{mm} h",
      "short.minutes": "{m} min",
      showingLast: "{error} – showing last known values",
      updated: "Updated {time}",
      loading: "Loading …",
      interval: "Refreshes every {minutes} min.",
      configError: "Configuration invalid: {error}",
      noProviders: "No providers enabled. Configuration: {path}",
      noneSignedIn: "You're not signed in to any provider yet.",
      openLogins: "Manage sign-ins",
    },
  };

  let lang = (navigator.language ?? "").toLowerCase().startsWith("de") ? "de" : "en";

  let platform = document.documentElement.dataset.platform;

  // Short labels can override the default per platform. Long hints share {store}.
  function t(key, vars = {}) {
    const texts = TEXTS[lang];
    const text = texts[`${key}.${platform}`] ?? texts[key] ?? TEXTS.de[key] ?? key;
    return text.replace(/\{(\w+)\}/g, (_, name) => String(
      name === "store" ? texts[`store.${platform}`] : vars[name] ?? ""
    ));
  }

  /** Re-apply all static text in the HTML. */
  function apply() {
    document.documentElement.lang = lang;
    for (const node of document.querySelectorAll("[data-i18n]")) {
      node.textContent = t(node.dataset.i18n);
    }
    // innerHTML only with our own static strings above - never with external data.
    for (const node of document.querySelectorAll("[data-i18n-html]")) {
      node.innerHTML = t(node.dataset.i18nHtml);
    }
    for (const node of document.querySelectorAll("[data-i18n-label]")) {
      const text = t(node.dataset.i18nLabel);
      node.title = text;
      node.setAttribute("aria-label", text);
    }
    for (const node of document.querySelectorAll("[data-i18n-aria]")) {
      node.setAttribute("aria-label", t(node.dataset.i18nAria));
    }
    for (const node of document.querySelectorAll("[data-i18n-placeholder]")) {
      node.placeholder = t(node.dataset.i18nPlaceholder);
    }
  }

  /** Refresh static and dynamic labels even if only the platform guess changed. */
  function setContext(nextLang, nextPlatform) {
    if (!TEXTS[nextLang]) nextLang = lang;
    if (!["windows", "macos", "linux"].includes(nextPlatform)) nextPlatform = platform;
    if (nextLang === lang && nextPlatform === platform) return false;
    lang = nextLang;
    platform = nextPlatform;
    document.documentElement.dataset.platform = platform;
    apply();
    return true;
  }

  // For date/time: 24-hour format in both languages.
  const locale = () => (lang === "de" ? "de-DE" : "en-GB");

  window.manaI18n = { t, setContext, apply, locale, get lang() { return lang; } };
  apply();
})();

// Texte des Panels auf Deutsch und Englisch.
//
// Welche Sprache gilt, entscheidet Rust (Einstellung + Windows-Sprache) und
// schickt sie mit jedem Snapshot (`snapshot.lang`). Bis der erste Snapshot da
// ist, raten wir aus der Browsersprache (= Windows-Sprache).
//
// Feste Texte im HTML tragen ein Attribut mit ihrem Schlüssel:
//   data-i18n="key"          -> Textinhalt
//   data-i18n-html="key"     -> Inhalt mit <code>/<em> (nur unsere eigenen Texte!)
//   data-i18n-label="key"    -> title + aria-label (Symbol-Buttons mit Tooltip)
//   data-i18n-aria="key"     -> nur aria-label (für Screenreader, ohne Tooltip)
//   data-i18n-placeholder    -> Platzhalter von Eingabefeldern
// Dynamische Texte holt main.js mit `manaI18n.t("key", { name: wert })`.

(() => {
  const TEXTS = {
    de: {
      settings: "Einstellungen",
      "pin.off": "Anheften – Panel bleibt offen (oder an der Titelzeile verschieben)",
      "pin.on": "Angeheftet – klicken, um wieder am Tray aufzuklappen",
      refresh: "Jetzt aktualisieren",
      "section.appearance": "Darstellung",
      "theme.label": "Farbschema",
      "theme.system": "Wie Taskleiste",
      "theme.light": "Hell",
      "theme.dark": "Dunkel",
      "section.language": "Sprache",
      "language.auto": "Wie Windows",
      "section.order": "Reihenfolge",
      "order.hint": "Karten in der Hauptansicht mit gedrückter Maustaste an die gewünschte Stelle ziehen.",
      "order.reset": "Zurücksetzen",
      "section.logins": "Anmeldungen",
      "auth.claude.recommended":
        "Empfohlen: „Mit Claude Code anmelden“ startet die offizielle Anmeldung von Claude Code (<code>claude auth login</code>) – der Browser öffnet sich, ManaTray findet die Anmeldung danach automatisch.",
      "auth.claude.alternative":
        "Alternative: Wert des Cookies <code>sessionKey</code> von claude.ai hier eintragen (Browser: Entwicklertools → Speicher → Cookies). Wird im Windows Credential Manager gespeichert. claude.ai blockiert solche Abfragen aber oft (Cloudflare).",
      "auth.hf":
        "Unter huggingface.co → Settings → Access Tokens einen <em>Fine-grained</em> Token anlegen, nur mit dem Recht „Billing → Read billing usage and payment method status“. Wird im Windows Credential Manager gespeichert.",
      "auth.magnific":
        "Im Magnific-Dashboard unter API einen API-Key anlegen (ab einem bezahlten Abo enthalten). Die Abfrage der Credits kostet laut Magnific nichts. Experimentell, noch ungetestet. Wird im Windows Credential Manager gespeichert.",
      "auth.copilot":
        "GitHub → Settings → Developer settings → Fine-grained tokens: Token mit der Kontoberechtigung „Plan“ (nur lesen) anlegen. Abo-Stufe in der Konfiguration im Abschnitt <code>[providers.copilot]</code> angeben: <code>plan = \"pro\"</code> (oder \"pro+\", \"max\"). Nur für selbst bezahlte Abos. Experimentell, noch ungetestet. Wird im Windows Credential Manager gespeichert.",
      "auth.zai":
        "z.ai → API Keys → Personal Coding Plan: Key anlegen (Form <code>id.secret</code>). Für BigModel (China) in der Konfiguration <code>region = \"china\"</code> setzen. Experimentell, noch ungetestet. Wird im Windows Credential Manager gespeichert.",
      "auth.minimax":
        "MiniMax-Plattform → Plan Details: den M-Plan-Key (<code>sk-cp-…</code>) kopieren, nicht den Pay-as-you-go-Key. Experimentell, noch ungetestet. Wird im Windows Credential Manager gespeichert.",
      "auth.kimi":
        "Kimi-Code-Konsole: API-Key anlegen (nicht der Key von platform.moonshot.ai). Für internationale Konten in der Konfiguration <code>region = \"global\"</code> setzen. Experimentell, noch ungetestet. Wird im Windows Credential Manager gespeichert.",
      "auth.mistral":
        "API-Key aus console.mistral.ai (API Keys) oder der Vibe-Key aus chat.mistral.ai → Code → Extensions. Experimentell, noch ungetestet. Wird im Windows Credential Manager gespeichert.",
      "auth.elevenlabs":
        "ElevenLabs → Developers → API Keys: Key anlegen (Lesezugriff auf „User“ genügt). Experimentell, noch ungetestet. Wird im Windows Credential Manager gespeichert.",
      "auth.deepl":
        "DeepL-Konto → API Keys: Key kopieren (Free-Keys enden auf <code>:fx</code>). Experimentell, noch ungetestet. Wird im Windows Credential Manager gespeichert.",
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
      "theme.system": "Match taskbar",
      "theme.light": "Light",
      "theme.dark": "Dark",
      "section.language": "Language",
      "language.auto": "System default",
      "section.order": "Order",
      "order.hint": "Drag cards in the main view to reorder them.",
      "order.reset": "Reset",
      "section.logins": "Sign-ins",
      "auth.claude.recommended":
        "Recommended: “Sign in with Claude Code” starts Claude Code's official sign-in (<code>claude auth login</code>) – your browser opens and ManaTray picks up the login automatically.",
      "auth.claude.alternative":
        "Alternative: enter the value of the <code>sessionKey</code> cookie from claude.ai here (browser: developer tools → storage → cookies). Stored in the Windows Credential Manager. claude.ai often blocks such requests, though (Cloudflare).",
      "auth.hf":
        "At huggingface.co → Settings → Access Tokens, create a <em>fine-grained</em> token with only the permission “Billing → Read billing usage and payment method status”. Stored in the Windows Credential Manager.",
      "auth.magnific":
        "Create an API key in the Magnific dashboard under API (included with a paid plan). According to Magnific, checking credits is free. Experimental, not yet tested. Stored in the Windows Credential Manager.",
      "auth.copilot":
        "GitHub → Settings → Developer settings → Fine-grained tokens: create a token with the account permission “Plan” (read-only). Set your plan in the configuration, in the <code>[providers.copilot]</code> section: <code>plan = \"pro\"</code> (or \"pro+\", \"max\"). Only for personally paid plans. Experimental, not yet tested. Stored in the Windows Credential Manager.",
      "auth.zai":
        "z.ai → API Keys → Personal Coding Plan: create a key (form <code>id.secret</code>). For BigModel (China), set <code>region = \"china\"</code> in the configuration. Experimental, not yet tested. Stored in the Windows Credential Manager.",
      "auth.minimax":
        "MiniMax platform → Plan Details: copy the M Plan key (<code>sk-cp-…</code>), not the pay-as-you-go key. Experimental, not yet tested. Stored in the Windows Credential Manager.",
      "auth.kimi":
        "Kimi Code console: create an API key (not the key from platform.moonshot.ai). For international accounts, set <code>region = \"global\"</code> in the configuration. Experimental, not yet tested. Stored in the Windows Credential Manager.",
      "auth.mistral":
        "API key from console.mistral.ai (API Keys) or the Vibe key from chat.mistral.ai → Code → Extensions. Experimental, not yet tested. Stored in the Windows Credential Manager.",
      "auth.elevenlabs":
        "ElevenLabs → Developers → API Keys: create a key (read access to “User” is enough). Experimental, not yet tested. Stored in the Windows Credential Manager.",
      "auth.deepl":
        "DeepL account → API Keys: copy your key (free keys end in <code>:fx</code>). Experimental, not yet tested. Stored in the Windows Credential Manager.",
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

  /** Text zum Schlüssel; `{name}` wird durch `vars.name` ersetzt. */
  function t(key, vars = {}) {
    const text = TEXTS[lang][key] ?? TEXTS.de[key] ?? key;
    return text.replace(/\{(\w+)\}/g, (_, name) => String(vars[name] ?? ""));
  }

  /** Alle festen Texte im HTML neu setzen. */
  function apply() {
    document.documentElement.lang = lang;
    for (const node of document.querySelectorAll("[data-i18n]")) {
      node.textContent = t(node.dataset.i18n);
    }
    // innerHTML nur mit unseren eigenen, festen Texten oben – nie mit Daten von außen.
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

  /** Sprache wechseln; gibt zurück, ob sich etwas geändert hat. */
  function setLang(next) {
    if (next === lang || !TEXTS[next]) return false;
    lang = next;
    apply();
    return true;
  }

  // Für Datum/Uhrzeit: 24-Stunden-Format in beiden Sprachen.
  const locale = () => (lang === "de" ? "de-DE" : "en-GB");

  window.manaI18n = { t, setLang, apply, locale, get lang() { return lang; } };
  apply();
})();

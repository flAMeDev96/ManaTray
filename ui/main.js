// Panel-Logik. `window.__TAURI__` stellt Tauri bereit (withGlobalTauri in tauri.conf.json).
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
// Texte in der aktuellen Sprache (siehe i18n.js).
const { t } = window.manaI18n;

const cardsEl = document.getElementById("cards");
const refreshBtn = document.getElementById("refresh");
const intervalEl = document.getElementById("interval");
const configErrorEl = document.getElementById("config-error");
const template = document.getElementById("card-template");

// Anbieter mit einem Key/Token, das man im Panel einträgt (Credential Manager).
// Die Hinweistexte stehen in i18n.js; `placeholder` fehlt = "API-Key".
// `action`: "login" = offizielles Login-Programm starten, "page" = Key-Seite öffnen
// (mit `actionLabel` als Beschriftung, Standard "Key-Seite öffnen").
const AUTH_PROVIDERS = [
  { kind: "claude", title: "Claude", hints: ["auth.claude.recommended", "auth.claude.alternative"], placeholder: "sk-ant-…", action: "login", actionLabel: "login.claude" },
  { kind: "huggingface", title: "Hugging Face (ZeroGPU)", hints: ["auth.hf"], placeholder: "hf_…", action: "page", actionLabel: "keypage.token" },
  { kind: "magnific", title: "Magnific (Credits)", hints: ["auth.magnific"], action: "page" },
  { kind: "copilot", title: "GitHub Copilot", hints: ["auth.copilot"], placeholder: "github_pat_…", action: "page", actionLabel: "keypage.token" },
  { kind: "zai", title: "z.ai (GLM Coding Plan)", hints: ["auth.zai"], action: "page" },
  { kind: "minimax", title: "MiniMax (M Plan)", hints: ["auth.minimax"], placeholder: "sk-cp-…", action: "page" },
  { kind: "kimi", title: "Kimi Code", hints: ["auth.kimi"], action: "page" },
  { kind: "mistral", title: "Mistral (Vibe / API)", hints: ["auth.mistral"], action: "page" },
  { kind: "elevenlabs", title: "ElevenLabs", hints: ["auth.elevenlabs"], action: "page" },
  { kind: "deepl", title: "DeepL API", hints: ["auth.deepl"], action: "page" },
];

/** Eine aufklappbare Anmelde-Karte. Texte bekommen nur i18n-Schlüssel;
 *  `manaI18n.apply()` setzt sie danach in der aktuellen Sprache ein. */
function buildAuthCard({ kind, title, hints, placeholder, action, actionLabel }) {
  const card = document.createElement("details");
  card.className = `card auth brand-${kind}`;
  card.dataset.provider = kind;
  card.hidden = true;
  card.append(el("summary", null, title));
  for (const key of hints) {
    const p = el("p", "muted");
    p.dataset.i18nHtml = key;
    card.append(p);
  }
  // Schnellweg: Login-Programm starten bzw. Key-Seite im Browser öffnen.
  if (action) {
    const quick = el("button", "quick-action");
    quick.type = "button";
    quick.dataset.i18n = actionLabel ?? "keypage.open";
    if (action === "login") quick.dataset.loginFor = kind; // render() sperrt ihn, solange der Login läuft
    quick.addEventListener("click", () =>
      action === "login" ? startLogin(kind) : openKeyPage(kind, card.querySelector(".status")),
    );
    card.append(quick);
  }
  const input = document.createElement("input");
  input.type = "password";
  input.autocomplete = "off";
  input.spellcheck = false;
  // Beschriftung für Screenreader (der Platzhalter allein zählt nicht).
  input.setAttribute("aria-label", title);
  if (placeholder) input.placeholder = placeholder;
  else input.dataset.i18nPlaceholder = "auth.apiKey";
  const row = el("div", "auth-row");
  const save = el("button", "save");
  save.type = "button";
  save.dataset.i18n = "auth.save";
  const clear = el("button", "clear");
  clear.type = "button";
  clear.dataset.i18n = "auth.clear";
  row.append(save, clear, el("span", "status muted"));
  card.append(input, row);
  return card;
}

// Login-Zustand pro Karte, nur im Panel: "starting" (Befehl unterwegs), "failed"
// oder ein Fehlertext. Ob ein Login *läuft*, meldet Rust im Snapshot (`login_running`),
// damit nichts hängen bleibt, falls ein Ereignis verloren geht.
const loginStates = new Map();

const isLoginRunning = (cardId) =>
  loginStates.get(cardId) === "starting" ||
  Boolean(snapshot?.providers.find((p) => p.id === cardId)?.login_running);

/** Startet das offizielle Login-Programm für eine Karte (Konsole + Browser). */
async function startLogin(cardId) {
  if (isLoginRunning(cardId)) return; // Doppelklick: nichts zweimal starten
  loginStates.set(cardId, "starting");
  render();
  try {
    await invoke("start_login", { cardId });
    loginStates.delete(cardId); // ab jetzt zeigt der Snapshot "läuft"
  } catch (err) {
    loginStates.set(cardId, String(err));
  }
  render();
}

/** Öffnet die Key-Seite des Anbieters; Fehler erscheinen in `statusEl`. */
async function openKeyPage(kind, statusEl) {
  try {
    await invoke("open_key_page", { kind });
  } catch (err) {
    if (statusEl) statusEl.textContent = String(err);
  }
}

/** Knopf "Anmelden"/"Neu anmelden" bzw. Hinweis "läuft …" für eine Karte. */
function loginControl(p, again) {
  if (isLoginRunning(p.id)) return el("span", "login-note muted", t("login.running"));
  const state = loginStates.get(p.id);
  const box = el("span", "login-control");
  const button = el("button", "login-button", t(again ? "login.again" : "login.start"));
  button.type = "button";
  button.addEventListener("click", (e) => {
    e.stopPropagation(); // nicht zusätzlich die Zeile/Karte anklicken
    startLogin(p.id);
  });
  box.append(button);
  if (state) box.append(el("span", "login-note muted", state === "failed" ? t("login.failed") : state));
  return box;
}

listen("login-finished", (event) => {
  const { card_id: cardId, ok } = event.payload;
  if (ok) loginStates.delete(cardId);
  else loginStates.set(cardId, "failed");
  render();
});

document.getElementById("auth-cards").append(...AUTH_PROVIDERS.map(buildAuthCard));
window.manaI18n.apply();

// Alle Anmelde-Karten (eine pro Provider mit Geheimnis).
const authCards = [...document.querySelectorAll(".auth[data-provider]")];

const mainView = document.getElementById("scroll");
const settingsView = document.getElementById("settings");
const settingsToggle = document.getElementById("settings-toggle");
const viewTitle = document.getElementById("view-title");
const providerList = document.getElementById("provider-list");

let snapshot = null;
// Pro Anbieter die Funktion, die "gespeichert / nichts gespeichert" abfragt,
// und für welche Anbieter das schon geschehen ist.
const statusUpdaters = new Map();
const statusChecked = new Set();

// ---------------------------------------------------------------------------
// Ansichten: Hauptpanel <-> Anmelde-Menü
// ---------------------------------------------------------------------------

function showSettings(show) {
  finishDrag();
  if (!show) clearSecretInputs();
  settingsView.hidden = !show;
  mainView.hidden = show;
  settingsToggle.setAttribute("aria-pressed", String(show));
  viewTitle.textContent = show ? t("settings") : "ManaTray";
}

settingsToggle.addEventListener("click", () => showSettings(settingsView.hidden));

// ---------------------------------------------------------------------------
// Stecknadel: Widget (angeheftet, frei platziert) oder Flyout am Tray.
// Verschieben an der Titelzeile heftet automatisch an (Rust meldet "panel-pinned").
// ---------------------------------------------------------------------------

const pinToggle = document.getElementById("pin-toggle");
let pinned = false;
let pinKnown = false; // schon eine Meldung von Rust da? Dann zählt die Startabfrage nicht mehr.

/** Stecknadel-Knopf beschriften (auch nach einem Sprachwechsel). */
function updatePinLabel() {
  const text = t(pinned ? "pin.on" : "pin.off");
  pinToggle.setAttribute("aria-pressed", String(pinned));
  pinToggle.title = text;
  pinToggle.setAttribute("aria-label", text);
}

function showPinned(value) {
  pinned = Boolean(value);
  pinKnown = true;
  updatePinLabel();
}

pinToggle.addEventListener("click", () => invoke("set_pinned", { pinned: !pinned }));
listen("panel-pinned", (event) => showPinned(event.payload));
invoke("get_pinned").then((value) => {
  if (!pinKnown) showPinned(value);
});

// Ziehen an der Titelzeile (nicht an den Knöpfen): Rust startet das Verschieben.
// Danach bleibt das Panel als Widget an der neuen Stelle.
document.getElementById("titlebar").addEventListener("mousedown", (e) => {
  if (e.button !== 0 || e.target.closest("button")) return;
  e.preventDefault(); // keinen Text markieren
  invoke("start_drag");
});

// Im Hauptpanel: alles außer "sicher nicht eingerichtet" (configured === false).
// Vor der ersten Abfrage (null) zeigen wir die Karte mit "Wird geladen …".
function isShownInMain(p) {
  return p.configured !== false;
}

// Statuszeile im Anmelde-Menü.
function providerState(p) {
  if (p.configured === null) return ["pending", t("state.pending")];
  if (p.configured === false) return ["missing", t("state.missing")];
  if (p.error) return ["error", t("state.error")];
  return ["ok", p.usage?.source ? t("state.okSource", { source: p.usage.source }) : t("state.ok")];
}

function renderProviderList() {
  const sorted = sortByOrder(snapshot.providers);
  providerList.replaceChildren(
    ...sorted.map((p, index) => {
      const row = el("div", `card provider-row brand-${p.kind}`);
      const icon = el("span", "icon");
      icon.setAttribute("aria-hidden", "true");
      renderIcon(icon, p);
      const [cls, text] = providerState(p);
      // Tastatur-Alternative zum Ziehen: Pfeile hoch/runter.
      const moves = el("span", "move-buttons");
      moves.append(
        moveButton(p, -1, index === 0),
        moveButton(p, +1, index === sorted.length - 1),
      );
      const stateEl = el("span", `state state-${cls}`, text);
      stateEl.title = text; // voller Text, falls gekürzt
      row.append(icon, el("span", "name", p.display_name), stateEl);
      if (p.login && (cls === "missing" || cls === "error" || isLoginRunning(p.id) || loginStates.has(p.id))) {
        row.append(loginControl(p, cls === "error"));
      }
      row.append(moves);
      makeRowOpenAuthCard(row, p.kind);
      return row;
    }),
  );
}

/** Klick (oder Enter) auf eine Anbieterzeile klappt die passende Anmelde-Karte
 *  auf und scrollt dorthin. Die Karten sind sonst zu, damit die Liste bei vielen
 *  Anbietern übersichtlich bleibt. */
function makeRowOpenAuthCard(row, kind) {
  const card = authCards.find((c) => c.dataset.provider === kind);
  if (!card) return; // z. B. Antigravity/ChatGPT: Anmeldung über die jeweilige CLI
  row.classList.add("clickable");
  const open = () => {
    card.open = true;
    card.scrollIntoView({ behavior: "smooth", block: "start" });
    card.querySelector("input")?.focus({ preventScroll: true });
  };
  // Für die Tastatur: Der Name wird ein echter Button (Enter und Leertaste
  // funktionieren dann von selbst, Screenreader erkennen ihn als Schaltfläche).
  const nameEl = row.querySelector(".name");
  const button = el("button", "name name-button", nameEl.textContent);
  button.type = "button";
  nameEl.replaceWith(button);
  // Mit der Maus reicht ein Klick irgendwo auf die Zeile – außer auf die Pfeile
  // (auch nicht auf einen gesperrten Pfeil oder die Lücke dazwischen).
  row.addEventListener("click", (e) => {
    if (!e.target.closest(".move-buttons, .login-control, .login-note")) open();
  });
}

function moveButton(p, delta, disabled) {
  const label = t(delta < 0 ? "moveUp" : "moveDown", { name: p.display_name });
  const button = el("button", "move", delta < 0 ? "↑" : "↓");
  button.type = "button";
  button.disabled = disabled;
  button.title = label;
  button.setAttribute("aria-label", label);
  button.dataset.move = `${p.id}:${delta}`;
  button.addEventListener("click", () => moveProvider(p.id, delta));
  return button;
}

/** Verschiebt einen Anbieter um eine Position (Tastatur-Weg zur Reihenfolge). */
function moveProvider(id, delta) {
  const ids = sortByOrder(snapshot.providers).map((p) => p.id);
  const i = ids.indexOf(id);
  const j = i + delta;
  if (i < 0 || j < 0 || j >= ids.length) return;
  [ids[i], ids[j]] = [ids[j], ids[i]]; // tauschen
  saveOrder(ids);
  render();
  // Nach dem Neuzeichnen gibt es neue Knöpfe: den Fokus auf den passenden setzen
  // (oder auf den anderen Pfeil, falls der Anbieter jetzt ganz oben/unten steht).
  const same = providerList.querySelector(`[data-move="${id}:${delta}"]`);
  const other = providerList.querySelector(`[data-move="${id}:${-delta}"]`);
  (same && !same.disabled ? same : other)?.focus();
}

// ---------------------------------------------------------------------------
// Darstellung: Wie Windows / Hell / Dunkel (Logik in theme.js)
// ---------------------------------------------------------------------------

for (const radio of document.querySelectorAll('input[name="theme"]')) {
  radio.checked = radio.value === window.manaTheme.get();
  radio.addEventListener("change", () => window.manaTheme.set(radio.value));
}

// ---------------------------------------------------------------------------
// Sprache: Wie Windows / Deutsch / English. Rust wendet sie an und speichert sie
// in der Konfiguration; der nächste Snapshot bringt die neue Sprache mit.
// ---------------------------------------------------------------------------

const languageRadios = [...document.querySelectorAll('input[name="language"]')];
const languageError = document.getElementById("language-error");

for (const radio of languageRadios) {
  radio.addEventListener("change", async () => {
    languageError.hidden = true;
    try {
      await invoke("set_language", { setting: radio.value });
    } catch (err) {
      // z. B. Konfiguration kaputt: Sprache gilt dann nur bis zum Neustart.
      languageError.textContent = String(err);
      languageError.hidden = false;
    }
  });
}

// ---------------------------------------------------------------------------
// Reihenfolge der Karten, gespeichert im localStorage
// ---------------------------------------------------------------------------

const ORDER_KEY = "manatray.order";

// Reihenfolge im Arbeitsspeicher; localStorage ist nur die Ablage. Fehlt der
// Speicher oder ist der Inhalt kaputt, gilt einfach die Standardreihenfolge.
let order = (() => {
  try {
    const stored = JSON.parse(localStorage.getItem(ORDER_KEY) ?? "[]");
    return Array.isArray(stored) ? stored.filter((id) => typeof id === "string") : [];
  } catch {
    return [];
  }
})();

/** Reihenfolge an Rust melden (für das Tray-Icon: oberste Karte). */
function reportOrder() {
  invoke("set_order", { ids: order }).catch(() => {});
}
reportOrder();

function saveOrder(ids) {
  order = ids;
  reportOrder();
  try {
    localStorage.setItem(ORDER_KEY, JSON.stringify(ids));
  } catch {
    // Nicht speicherbar: gilt dann nur bis zum Neustart.
  }
}

/** Sortiert nach gespeicherter Reihenfolge; unbekannte (neue) Anbieter hinten,
 *  in ihrer Standardreihenfolge. Die Originalliste bleibt unverändert. */
function sortByOrder(providers) {
  const rank = (p) => {
    const i = order.indexOf(p.id);
    return i === -1 ? order.length + providers.indexOf(p) : i;
  };
  return [...providers].sort((a, b) => rank(a) - rank(b));
}

/** Neue Reihenfolge der *sichtbaren* Karten übernehmen. Ausgeblendete Anbieter
 *  (z. B. gerade abgemeldet) behalten ihren Platz: Nur die Plätze der sichtbaren
 *  werden neu besetzt. Beispiel: [A, B, C], B ausgeblendet, C vor A gezogen
 *  -> [C, B, A] (B bleibt in der Mitte). */
function saveVisibleOrder(visible) {
  const all = sortByOrder(snapshot.providers).map((p) => p.id);
  const slots = all.flatMap((id, index) => (visible.includes(id) ? [index] : []));
  visible.forEach((id, k) => (all[slots[k]] = id));
  saveOrder(all);
}

document.getElementById("order-reset").addEventListener("click", () => {
  order = [];
  reportOrder();
  try {
    localStorage.removeItem(ORDER_KEY);
  } catch {
    // egal: im Arbeitsspeicher ist sie zurückgesetzt
  }
  render();
});

// ---------------------------------------------------------------------------
// Drag & Drop in der Hauptansicht
// ---------------------------------------------------------------------------

// Laufender Zug: die gezogene Karte, die Reihenfolge beim Start und ob wirklich
// abgelegt wurde. Solange `drag` gesetzt ist, baut `render()` nichts neu.
let drag = null;

const visibleIds = () =>
  [...cardsEl.querySelectorAll(":scope > .card[data-id]")].map((c) => c.dataset.id);

// Ziehbar ist eine Karte nur am Kopf (Symbol und Name). So bleiben Klicks auf
// Aufklappbereiche wie "Claude & GPT" normale Klicks, auch wenn die Hand zuckt.
cardsEl.addEventListener("pointerdown", (e) => {
  const card = e.target.closest?.(".card[data-id]");
  if (card) card.draggable = cardsEl.classList.contains("sortable") && !!e.target.closest(".card-head");
});

cardsEl.addEventListener("dragstart", (e) => {
  const card = e.target.closest?.(".card[data-id]");
  if (!card?.draggable) {
    e.preventDefault();
    return;
  }
  drag = { card, startOrder: visibleIds(), dropped: false };
  card.classList.add("dragging");
  e.dataTransfer.effectAllowed = "move";
  e.dataTransfer.setData("text/plain", card.dataset.id);
});

// Am Rand der scrollbaren Ansicht mitscrollen, damit man weit entfernte Plätze erreicht.
function autoScroll(y) {
  const box = mainView.getBoundingClientRect();
  if (y < box.top + 40) mainView.scrollTop -= 12;
  else if (y > box.bottom - 40) mainView.scrollTop += 12;
}

// Hängt an der ganzen Ansicht (nicht nur an #cards), damit auch die Abstände
// zwischen den Karten und der Rand unten als Ziel funktionieren.
mainView.addEventListener("dragover", (e) => {
  if (!drag) return;
  e.preventDefault(); // erlaubt das Ablegen
  e.dataTransfer.dropEffect = "move";
  autoScroll(e.clientY);
  // Einfügen vor der ersten Karte, deren Mitte unter dem Mauszeiger liegt.
  const others = [...cardsEl.querySelectorAll(":scope > .card[data-id]")].filter((c) => c !== drag.card);
  const next =
    others.find((c) => {
      const box = c.getBoundingClientRect();
      return e.clientY < box.top + box.height / 2;
    }) ?? null;
  // Nur verschieben, wenn sich etwas ändert. `insertBefore(x, null)` hängt ans Ende.
  if (drag.card.nextElementSibling !== next) cardsEl.insertBefore(drag.card, next);
});

mainView.addEventListener("drop", (e) => {
  if (!drag) return;
  e.preventDefault();
  drag.dropped = true;
});

/** Zug beenden. Gespeichert wird nur bei echtem Ablegen mit geänderter Reihenfolge;
 *  sonst (Esc, außerhalb losgelassen, Panel versteckt) stellt `render()` den
 *  vorherigen Stand wieder her. Darf mehrfach aufgerufen werden. */
function finishDrag() {
  if (!drag) return;
  const { card, startOrder, dropped } = drag;
  drag = null;
  card.classList.remove("dragging");
  const now = visibleIds();
  if (dropped && now.join() !== startOrder.join()) saveVisibleOrder(now);
  render();
}

document.addEventListener("dragend", finishDrag);
// Verliert das Panel den Fokus, versteckt es sich – dann kommt evtl. kein
// `dragend` mehr. Ohne diese Absicherung bliebe `render()` dauerhaft blockiert.
window.addEventListener("blur", finishDrag);
document.addEventListener("visibilitychange", () => {
  if (document.hidden) finishDrag();
});

// Von außen hereingezogene Dateien/Links abweisen: Sonst würde WebView2 sie
// öffnen und ManaTray verlassen (Tauris eigene Datei-Annahme ist für das
// Drag & Drop der Karten abgeschaltet, siehe tauri.conf.json).
window.addEventListener("dragover", (e) => {
  if (drag) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = "none";
});
window.addEventListener("drop", (e) => e.preventDefault());
// Balken in Markenfarbe, erst bei wenig Rest Warnfarbe.
// Gleiche Schwellen wie das Tray-Icon (src/tray.rs, `color_for`).
function level(fraction) {
  if (fraction >= 0.2) return "ok";
  if (fraction >= 0.1) return "amber";
  return "red";
}

// Symbol je Anbieter: SVG aus dem <svg class="sprite"> in index.html,
// bei Hugging Face das Emoji, sonst der erste Buchstabe.
const SVG_NS = "http://www.w3.org/2000/svg";
const SVG_ICONS = new Set([
  "claude", "antigravity", "magnific", "chatgpt",
  "copilot", "zai", "minimax", "kimi", "mistral", "elevenlabs", "deepl",
]);
const TEXT_ICONS = { huggingface: "🤗" };

function renderIcon(target, provider) {
  // Nach Art, nicht nach ID: Alle ChatGPT-Karten bekommen dasselbe Symbol.
  if (SVG_ICONS.has(provider.kind)) {
    const svg = document.createElementNS(SVG_NS, "svg");
    const use = document.createElementNS(SVG_NS, "use");
    use.setAttribute("href", `#icon-${provider.kind}`);
    svg.append(use);
    target.append(svg);
  } else {
    target.textContent = TEXT_ICONS[provider.kind] ?? provider.display_name.charAt(0);
  }
}

// Gleiche Logik wie `format_reset` in src/model.rs.
function resetText(iso) {
  const seconds = Math.floor((new Date(iso) - Date.now()) / 1000);
  if (seconds <= 0) return t("reset.due");
  const minutes = Math.floor(seconds / 60);
  const d = Math.floor(minutes / 1440);
  const h = Math.floor((minutes % 1440) / 60);
  const m = minutes % 60;
  if (d > 0) return t("reset.days", { d, h });
  if (h > 0) return t("reset.hours", { h, m });
  if (m > 0) return t("reset.minutes", { m });
  return t("reset.lessThanMinute");
}

// Zeitformate passend zur Sprache; werden beim Sprachwechsel neu angelegt.
let timeFmt, dateTimeFmt;
function makeFormats() {
  const locale = window.manaI18n.locale();
  timeFmt = new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" });
  dateTimeFmt = new Intl.DateTimeFormat(locale, {
    weekday: "short", day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit",
  });
}
makeFormats();

function formatReset(iso) {
  const at = new Date(iso);
  const sameDay = at.toDateString() === new Date().toDateString();
  return `${resetText(iso)} (${sameDay ? timeFmt.format(at) : dateTimeFmt.format(at)})`;
}

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function renderWindow(w) {
  const box = el("div", "window");
  const row = el("div", "window-row");
  row.append(el("span", "label", w.label));
  const known = w.remaining_fraction !== null;
  const lvl = known ? level(w.remaining_fraction) : null;
  const percent = el("span", "percent", known ? `${Math.round(w.remaining_fraction * 100)} %` : t("unknown"));
  if (lvl && lvl !== "ok") percent.classList.add(`level-${lvl}-text`);
  row.append(percent);

  const bar = el("div", known ? "bar" : "bar unknown");
  if (known) {
    const fill = el("span", `level-${lvl}`);
    fill.style.width = `${(w.remaining_fraction * 100).toFixed(1)}%`;
    bar.append(fill);
  }
  box.append(row, bar);
  // Zusatzinfo (z. B. "180 von 300 s übrig") und Reset in einer Zeile.
  const info = [w.detail, w.resets_at ? formatReset(w.resets_at) : null].filter(Boolean);
  if (info.length) {
    const reset = el("div", "reset", info.join(" · "));
    // Für refreshCountdowns: Zeitpunkt und Zusatztext merken, um nur den Text neu zu setzen.
    if (w.resets_at) {
      reset.dataset.resetsAt = w.resets_at;
      reset.dataset.detail = w.detail ?? "";
    }
    box.append(reset);
  }
  return box;
}

// Welche Aufklappbereiche offen sind (Schlüssel "provider:gruppe"). Die Karten
// werden bei jedem Update neu gebaut; so bleibt ein geöffneter Bereich offen.
const openGroups = new Set();

// `index` statt Gruppenname als Schlüssel: Der Name ist übersetzt und ändert sich
// beim Sprachwechsel, die Position der Gruppe nicht.
function renderCollapsedGroup(providerId, index, name, windows) {
  const key = `${providerId}:${index}`;
  const details = el("details", "group collapsible");
  details.open = openGroups.has(key);
  details.addEventListener("toggle", () => {
    if (details.open) openGroups.add(key);
    else openGroups.delete(key);
  });

  // Im Kopf der niedrigste bekannte Wert, damit man auch zugeklappt sieht, ob es eng wird.
  const summary = el("summary");
  summary.append(el("span", "group-name", name));
  const known = windows.map((w) => w.remaining_fraction).filter((f) => f !== null);
  if (known.length) {
    const lowest = Math.min(...known);
    const value = el("span", "percent group-summary", `${Math.round(lowest * 100)} %`);
    const lvl = level(lowest);
    if (lvl !== "ok") value.classList.add(`level-${lvl}-text`);
    summary.append(value);
  }
  details.append(summary);
  windows.forEach((w) => details.append(renderWindow(w)));
  return details;
}

function renderCard(p) {
  const card = template.content.firstElementChild.cloneNode(true);
  // Farbe/Symbol nach Art (alle ChatGPT-Karten grün), Reihenfolge nach eindeutiger ID.
  card.classList.add(`brand-${p.kind}`);
  card.dataset.id = p.id;
  renderIcon(card.querySelector(".icon"), p);
  card.querySelector(".name").textContent = p.display_name;
  card.querySelector(".plan").textContent = p.usage?.plan ?? "";

  const errorEl = card.querySelector(".error");
  if (p.error) {
    errorEl.hidden = false;
    errorEl.textContent = p.usage ? t("showingLast", { error: p.error }) : p.error;
    if (p.login) {
      errorEl.append(document.createElement("br"), loginControl(p, true));
    }
  }

  // Fenster nach Gruppe zusammenfassen (Map behält die Reihenfolge bei).
  const groups = new Map();
  for (const w of p.usage?.windows ?? []) {
    const key = w.group ?? "";
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(w);
  }
  const groupsEl = card.querySelector(".groups");
  // `entries()` liefert zusätzlich die Position (0, 1, …) jeder Gruppe.
  for (const [index, [name, windows]] of [...groups].entries()) {
    // Gruppen, deren Fenster alle als "collapsed" markiert sind, kommen in einen
    // Aufklappbereich (z. B. "Claude & GPT (über Antigravity)").
    if (name && windows.every((w) => w.collapsed)) {
      groupsEl.append(renderCollapsedGroup(p.id, index, name, windows));
      continue;
    }
    const g = el("div", "group");
    if (name) g.append(el("div", "group-name", name));
    windows.forEach((w) => g.append(renderWindow(w)));
    groupsEl.append(g);
  }

  const updated = card.querySelector(".updated");
  if (p.updated_at) {
    const source = p.usage?.source ? ` · ${p.usage.source}` : "";
    updated.textContent = t("updated", { time: timeFmt.format(new Date(p.updated_at)) }) + source;
  } else if (!p.error) {
    updated.textContent = t("loading");
  }

  return card;
}

/** Sprache und Version aus dem Snapshot übernehmen (auch während eines Zugs). */
function applySnapshotSettings() {
  // Alte Login-Fehler verwerfen, sobald die Karte wieder Werte liefert.
  for (const p of snapshot.providers) {
    if (p.configured === true && !p.error && loginStates.get(p.id) !== "starting") loginStates.delete(p.id);
  }
  // Schnellweg-Knöpfe (z. B. "Mit Claude Code anmelden") sperren, solange der Login läuft.
  for (const button of document.querySelectorAll("[data-login-for]")) {
    button.disabled = isLoginRunning(button.dataset.loginFor);
  }
  if (window.manaI18n.setLang(snapshot.lang)) {
    makeFormats();
    updatePinLabel();
    if (!settingsView.hidden) viewTitle.textContent = t("settings");
    // "gespeichert / nichts gespeichert" neu abfragen, damit es in der neuen Sprache steht.
    statusChecked.clear();
  }
  for (const radio of languageRadios) radio.checked = radio.value === snapshot.language_setting;
  applyLook(snapshot.look);
  versionEl.textContent = t("version", { version: snapshot.app_version });
}
const versionEl = document.getElementById("version");

/** "#rrggbb" -> "#000000" oder "#ffffff", je nachdem, was besser lesbar ist
 *  (relative Helligkeit nach WCAG). Ohne Farbe: `undefined` (CSS-Standard gilt). */
function textColorOn(hex) {
  const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(hex ?? "");
  if (!m) return undefined;
  const [r, g, b] = m.slice(1).map((part) => {
    const c = parseInt(part, 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return luminance > 0.18 ? "#000000" : "#ffffff";
}

/** Windows-Optik übernehmen: Akzentfarben als CSS-Variablen, durchscheinend ja/nein.
 *  (`style.setProperty` ist mit der strengen CSP erlaubt, Inline-Styles im HTML nicht.) */
function applyLook(look) {
  const root = document.documentElement;
  const setVar = (name, value) =>
    value ? root.style.setProperty(name, value) : root.style.removeProperty(name);
  setVar("--sys-accent-on-dark", look?.accent_on_dark);
  setVar("--sys-accent-on-light", look?.accent_on_light);
  // Schrift auf Akzentflächen: schwarz auf hellen, weiß auf dunklen Akzentfarben.
  setVar("--sys-on-accent-on-dark", textColorOn(look?.accent_on_dark));
  setVar("--sys-on-accent-on-light", textColorOn(look?.accent_on_light));
  root.classList.toggle("translucent", Boolean(look?.translucent));
  window.manaTheme.setTaskbar(look?.taskbar_color, look?.taskbar_light);
}

function render() {
  if (!snapshot || drag) return;
  intervalEl.textContent = t("interval", { minutes: snapshot.refresh_minutes });
  refreshBtn.disabled = snapshot.refreshing;
  refreshBtn.classList.toggle("spinning", snapshot.refreshing);

  configErrorEl.hidden = !snapshot.config_error;
  configErrorEl.textContent = snapshot.config_error
    ? t("configError", { error: snapshot.config_error })
    : "";

  for (const card of authCards) {
    // Anmelde-Karten gelten pro Anbieter-Art (`kind`), nicht pro einzelner Karte.
    const kind = card.dataset.provider;
    const ofKind = snapshot.providers.filter((p) => p.kind === kind);
    card.hidden = ofKind.length === 0;
    // Gespeicherten Status nur für aktive Anbieter abfragen, einmal nach dem Start.
    if (ofKind.length > 0 && !statusChecked.has(kind)) {
      statusChecked.add(kind);
      statusUpdaters.get(kind)?.();
    }
  }
  renderProviderList();

  // Scrollposition merken, sonst springt das Panel bei jedem Update nach oben.
  const scrollTop = mainView.scrollTop;
  const shown = sortByOrder(snapshot.providers).filter(isShownInMain);
  // Ziehen nur sinnvoll, wenn es mindestens zwei Karten gibt.
  cardsEl.classList.toggle("sortable", shown.length > 1);
  cardsEl.replaceChildren();
  if (snapshot.providers.length === 0) {
    cardsEl.append(el("p", "empty", t("noProviders", { path: snapshot.config_path })));
  } else if (shown.length === 0) {
    const empty = el("div", "empty");
    const button = el("button", null, t("openLogins"));
    button.type = "button";
    button.addEventListener("click", () => showSettings(true));
    empty.append(el("p", null, t("noneSignedIn")), button);
    cardsEl.append(empty);
  } else {
    shown.forEach((p) => cardsEl.append(renderCard(p)));
  }
  mainView.scrollTop = scrollTop;
}

refreshBtn.addEventListener("click", () => invoke("refresh_now"));

// Jede Anmelde-Karte bekommt dieselbe Logik; `provider` sagt Rust, welches Geheimnis gemeint ist.
for (const card of authCards) {
  const provider = card.dataset.provider;
  const input = card.querySelector("input");
  const status = card.querySelector(".status");

  const updateStatus = async () => {
    try {
      const saved = await invoke("secret_saved", { provider });
      status.textContent = saved ? t("auth.saved") : t("auth.notSaved");
    } catch (err) {
      status.textContent = String(err);
    }
  };

  // Nur Speichern/Entfernen: der Schnellweg-Knopf gehört nicht zur Sperre.
  const buttons = [...card.querySelectorAll(".save, .clear")];

  // Während eine Aktion läuft, Buttons sperren: verhindert, dass ein Doppelklick
  // ein zweites Mal (dann mit leerem Feld) speichert und "gespeichert" überschreibt.
  const runLocked = async (action) => {
    if (buttons.some((b) => b.disabled)) return;
    buttons.forEach((b) => (b.disabled = true));
    try {
      await action();
      await updateStatus();
    } catch (err) {
      status.textContent = String(err);
    } finally {
      buttons.forEach((b) => (b.disabled = false));
    }
  };

  card.querySelector(".save").addEventListener("click", () =>
    runLocked(async () => {
      await invoke("set_secret", { provider, value: input.value });
      input.value = "";
      input.blur();
    }),
  );

  card.querySelector(".clear").addEventListener("click", () =>
    runLocked(() => invoke("clear_secret", { provider })),
  );

  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") card.querySelector(".save").click();
  });
  // Nicht sofort aufrufen: erst `render()` weiß, ob der Anbieter aktiv ist.
  statusUpdaters.set(provider, updateStatus);
}

// Eingetippte Zugangsdaten nicht im Fenster liegen lassen: beim Verlassen des
// Anmelde-Menüs und beim Verstecken des Panels alle Eingabefelder leeren.
function clearSecretInputs() {
  authCards.forEach((card) => (card.querySelector("input").value = ""));
}
document.addEventListener("visibilitychange", () => {
  if (document.hidden) clearSecretInputs();
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    // Erst aus dem Anmelde-Menü zurück, beim zweiten Esc Panel schließen.
    if (!settingsView.hidden) showSettings(false);
    else invoke("hide_panel");
  }
  if (e.key === "F5") { e.preventDefault(); invoke("refresh_now"); }
});

// Rechtsklick-Menü des Browsers abschalten, das Panel soll sich wie eine App anfühlen.
document.addEventListener("contextmenu", (e) => e.preventDefault());

listen("snapshot", (event) => {
  snapshot = event.payload;
  applySnapshotSettings();
  render();
});

// Countdowns regelmäßig neu berechnen – nur die Hauptansicht und nur, wenn sie
// sichtbar ist. Das Anmelde-Menü ändert sich nur mit einem neuen Snapshot.
function refreshCountdowns() {
  if (document.hidden || mainView.hidden) return;
  // Nur die Countdown-Texte neu setzen, nicht alle Karten neu bauen: Sonst gingen
  // Klicks auf Knöpfe (z. B. "Neu anmelden") verloren, die gerade ersetzt werden.
  for (const reset of cardsEl.querySelectorAll(".reset[data-resets-at]")) {
    const parts = [reset.dataset.detail, formatReset(reset.dataset.resetsAt)].filter(Boolean);
    reset.textContent = parts.join(" · ");
  }
}
setInterval(refreshCountdowns, 30_000);
// Beim Öffnen des Panels sofort aktuelle Countdowns zeigen.
window.addEventListener("focus", refreshCountdowns);

// Startzustand holen. Ist schon ein (neueres) Event angekommen, nicht überschreiben.
invoke("get_snapshot").then((s) => {
  if (snapshot === null) {
    snapshot = s;
    applySnapshotSettings();
    render();
  }
});

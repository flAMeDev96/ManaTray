// Farbschema: "system" (wie die Taskleiste), "light" oder "dark".
// Läuft vor dem Zeichnen (ohne defer eingebunden), damit nichts kurz in der
// falschen Farbe aufblitzt. Die Wahl liegt im localStorage des Panels.
//
// Ergebnis ist ein Attribut am <html>-Element: data-theme="light" oder "dark".
// style.css richtet sich nur nach diesem Attribut.
(function () {
  const KEY = "manatray.theme";
  const systemLight = window.matchMedia("(prefers-color-scheme: light)");

  // Aktuelle Wahl im Arbeitsspeicher. localStorage ist nur die Ablage: Kann es
  // nicht gelesen/geschrieben werden, funktioniert die Umschaltung trotzdem
  // (nur eben nicht über einen Neustart hinweg).
  let choice = "system";
  try {
    const value = localStorage.getItem(KEY);
    if (value === "light" || value === "dark") choice = value;
  } catch {
    // Speicher nicht verfügbar: bei "Wie Windows" bleiben.
  }

  // Taskleiste (von Rust, siehe main.js applyLook): Farbe und ob sie hell ist.
  // Bis die erste Meldung da ist, gilt der App-Modus von Windows.
  let taskbar = null;

  function apply() {
    const root = document.documentElement;
    const followTaskbar = choice === "system" && taskbar?.color;
    const systemIsLight = taskbar ? taskbar.light : systemLight.matches;
    root.dataset.theme = choice === "system" ? (systemIsLight ? "light" : "dark") : choice;
    // Bei "Wie Taskleiste" färbt die Taskleistenfarbe das ganze Panel (style.css).
    if (followTaskbar) {
      root.dataset.taskbar = "";
      root.style.setProperty("--taskbar-bg", taskbar.color);
    } else {
      delete root.dataset.taskbar;
      root.style.removeProperty("--taskbar-bg");
    }
  }

  // Ändert Windows das Farbschema, folgt das Panel sofort (nur bei "Wie Windows").
  systemLight.addEventListener("change", apply);
  apply();

  // Für main.js: lesen und setzen. Ist immer vorhanden, auch ohne localStorage.
  window.manaTheme = {
    get: () => choice,
    /** Von main.js mit jedem Snapshot: aktuelle Taskleistenfarbe. */
    setTaskbar(color, light) {
      if (taskbar?.color === color && taskbar?.light === light) return;
      taskbar = color ? { color, light: Boolean(light) } : null;
      apply();
    },
    set(value) {
      choice = value === "light" || value === "dark" ? value : "system";
      try {
        if (choice === "system") localStorage.removeItem(KEY);
        else localStorage.setItem(KEY, choice);
      } catch {
        // Nicht speicherbar: gilt dann nur bis zum Neustart.
      }
      apply();
    },
  };
})();

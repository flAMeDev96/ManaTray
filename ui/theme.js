// Color scheme: "system" (matches the taskbar), "light", or "dark".
// Runs before first paint (loaded without defer) so nothing briefly flashes
// in the wrong color. The choice is stored in the panel's localStorage.
//
// Result is an attribute on the <html> element: data-theme="light" or "dark".
// style.css only keys off this attribute.
(function () {
  const KEY = "manatray.theme";
  const systemLight = window.matchMedia("(prefers-color-scheme: light)");

  // Current choice in memory. localStorage is only for persistence: if it cannot
  // be read/written, switching still works (just not across restarts).
  let choice = "system";
  try {
    const value = localStorage.getItem(KEY);
    if (value === "light" || value === "dark") choice = value;
  } catch {
    // Storage unavailable: stay on "Match Windows".
  }

  // Taskbar (from Rust, see main.js applyLook): color and whether it is light.
  // Until the first message arrives, the Windows app mode applies.
  let taskbar = null;

  function apply() {
    const root = document.documentElement;
    const followTaskbar = choice === "system" && taskbar?.color;
    const systemIsLight = taskbar ? taskbar.light : systemLight.matches;
    root.dataset.theme = choice === "system" ? (systemIsLight ? "light" : "dark") : choice;
    // For "Match taskbar", the taskbar color tints the whole panel (style.css).
    if (followTaskbar) {
      root.dataset.taskbar = "";
      root.style.setProperty("--taskbar-bg", taskbar.color);
    } else {
      delete root.dataset.taskbar;
      root.style.removeProperty("--taskbar-bg");
    }
  }

  // Follow immediately when Windows changes its color scheme (only for "Match Windows").
  systemLight.addEventListener("change", apply);
  apply();

  // For main.js: get and set. Always available, even without localStorage.
  window.manaTheme = {
    get: () => choice,
    /** From main.js with every snapshot: current taskbar color. */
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
        // Cannot be saved: only applies until restart.
      }
      apply();
    },
  };
})();

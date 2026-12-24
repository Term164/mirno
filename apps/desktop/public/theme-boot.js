// Paints the first frame in the chosen theme. This file runs before the page is drawn, and the
// window's own code only afterwards. Without it a person who chose another theme than Mirno's
// would see Mirno's colours for a moment at every start.
//
// It reads what `src/lib/prefs.svelte.ts` stored for it and sets nothing but colours: a name of a
// Mirno property and six hexadecimal digits. The preferences set the theme again once they load.
(function () {
  try {
    var root = document.documentElement;
    var mode = localStorage.getItem("mirno.theme");
    var chosen = mode === "light" || mode === "dark";
    if (chosen) root.setAttribute("data-theme", mode);
    var dark = chosen ? mode === "dark" : matchMedia("(prefers-color-scheme: dark)").matches;
    var paint = JSON.parse(localStorage.getItem("mirno.theme.paint") || "null");
    var colors = paint && paint[dark ? "dark" : "light"];
    if (!colors || typeof colors !== "object") return;
    Object.keys(colors).forEach(function (name) {
      if (/^--mirno-[a-z-]+$/.test(name) && /^#[0-9a-f]{6}$/.test(colors[name]))
        root.style.setProperty(name, colors[name]);
    });
  } catch (_) {
    // Without storage the window starts in Mirno's own colours.
  }
})();

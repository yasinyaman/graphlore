// graphlore's website: copy buttons, and which view of the demo is shown.
// Every page reads without it.
(function () {
  "use strict";

  function copyButton(text) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "copy";
    button.textContent = "Copy";
    button.addEventListener("click", function () {
      navigator.clipboard.writeText(text()).then(function () {
        button.textContent = "Copied";
        button.classList.add("done");
        setTimeout(function () {
          button.textContent = "Copy";
          button.classList.remove("done");
        }, 1500);
      });
    });
    return button;
  }

  if (navigator.clipboard) {
    for (const row of document.querySelectorAll(".cmd")) {
      const code = row.querySelector("code");
      row.append(copyButton(function () { return code.textContent; }));
    }
    for (const pre of document.querySelectorAll(".prose pre")) {
      const code = pre.querySelector("code") || pre;
      const text = code.textContent;
      pre.append(copyButton(function () { return text.replace(/\n$/, ""); }));
    }
  }

  const views = document.querySelectorAll(".views a");
  for (const view of views) {
    view.addEventListener("click", function () {
      for (const other of views) other.removeAttribute("aria-current");
      view.setAttribute("aria-current", "true");
    });
  }
})();

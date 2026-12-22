(function () {
  "use strict";
  var root = document.documentElement;
  if (root) root.setAttribute("data-oxide-firefox-sample", "1");
  if (typeof browser !== "undefined" && browser.runtime && browser.runtime.id) {
    root.setAttribute("data-oxide-ext-id", browser.runtime.id);
  }
})();

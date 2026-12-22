(function () {
  "use strict";
  var root = document.documentElement;
  if (root) root.setAttribute("data-oxide-chrome-sample", "1");
  if (typeof chrome !== "undefined" && chrome.runtime && chrome.runtime.id) {
    root.setAttribute("data-oxide-ext-id", chrome.runtime.id);
  }
})();

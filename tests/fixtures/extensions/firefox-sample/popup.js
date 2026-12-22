(function () {
  "use strict";
  var status = document.getElementById("status");
  function show(text) { if (status) status.textContent = text; }
  browser.storage.local.get("note").then(function (data) {
    show(data && data.note ? String(data.note) : "empty");
  });
  document.getElementById("save").addEventListener("click", function () {
    browser.storage.local.set({ note: "firefox" }).then(function () {
      return browser.storage.local.get("note");
    }).then(function (data) {
      show(data && data.note ? String(data.note) : "empty");
    });
  });
})();

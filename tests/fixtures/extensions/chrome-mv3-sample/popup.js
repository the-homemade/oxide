(function () {
  "use strict";
  var status = document.getElementById("status");
  function show(text) { if (status) status.textContent = text; }
  chrome.storage.onChanged.addListener(function (changes, area) {
    if (area === "local" && changes.note) {
      show("changed: " + (changes.note.newValue || ""));
    }
  });
  chrome.storage.local.get("note", function (data) {
    show(data && data.note ? String(data.note) : "empty");
  });
  document.getElementById("save").addEventListener("click", function () {
    chrome.storage.local.set({ note: "saved" }, function () {
      chrome.storage.local.get("note", function (data) {
        show(data && data.note ? String(data.note) : "empty");
      });
    });
  });
  document.getElementById("remove").addEventListener("click", function () {
    chrome.storage.local.remove("note", function () {
      show("removed");
    });
  });
})();

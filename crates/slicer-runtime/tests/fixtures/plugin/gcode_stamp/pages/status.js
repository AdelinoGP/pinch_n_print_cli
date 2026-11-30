(function () {
  var statusEl = document.getElementById("status");
  var payloadEl = document.getElementById("payload");

  if (!window.pnpPlugin || typeof window.pnpPlugin.pageData !== "function") {
    statusEl.className = "status error";
    statusEl.textContent = "Error: window.pnpPlugin.pageData bridge is unavailable.";
    return;
  }

  window.pnpPlugin
    .pageData("status", "{}")
    .then(function (raw) {
      var parsed = JSON.parse(raw);
      statusEl.className = "status";
      statusEl.textContent =
        "Verified bridge response: stage=" +
        parsed.stage +
        ", stamp_count=" +
        parsed.stamp_count;
      payloadEl.textContent = JSON.stringify(parsed, null, 2);
    })
    .catch(function (err) {
      statusEl.className = "status error";
      statusEl.textContent = "Bridge error: " + String(err);
    });
})();

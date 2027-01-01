// Runs in the page of Discord before its own scripts: once the user is logged in there, the page
// signs its requests, and the first of them gives TurboCord the session to keep.
(() => {
  "use strict";
  if (location.origin !== "https://discord.com") return;
  let given = false;
  const give = (name, value) => {
    if (given || String(name).toLowerCase() !== "authorization") return;
    // Before the login there may be "undefined".
    if (typeof value !== "string" || value.length < 50) return;
    given = true;
    window.ipc.postMessage(value);
  };
  const set = XMLHttpRequest.prototype.setRequestHeader;
  XMLHttpRequest.prototype.setRequestHeader = function (name, value) {
    give(name, value);
    return set.apply(this, arguments);
  };
  const ask = window.fetch;
  window.fetch = function (input, init) {
    try {
      const own = init && init.headers ? new Headers(init.headers) : input instanceof Request ? input.headers : null;
      if (own) give("authorization", own.get("authorization"));
    } catch {
      // A request that `fetch` itself is about to refuse.
    }
    return ask.apply(this, arguments);
  };
})();

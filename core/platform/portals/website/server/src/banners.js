(function () {
  var boxes = document.querySelectorAll('[data-cms-banner]');
  if (!boxes.length) return;
  function analytics() {
    var m = document.cookie.match(/(?:^|; )cms_consent=([^;]*)/);
    return !!m && /^v1\.a1\./.test(decodeURIComponent(m[1]));
  }
  var closed = {};
  try { closed = JSON.parse(localStorage.getItem('cms_closed') || '{}') || {}; } catch (e) { closed = {}; }
  var shown = {};
  var sent = {};
  function send(box, event) {
    if (!analytics()) return;
    var url = box.getAttribute('data-cms-api') + '/banners/' + encodeURIComponent(box.getAttribute('data-cms-banner')) + '/count';
    var body = JSON.stringify({ event: event, analytics: true });
    try {
      if (navigator.sendBeacon && navigator.sendBeacon(url, new Blob([body], { type: 'application/json' }))) return;
    } catch (e) { /* fall through to fetch */ }
    try { fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: body, keepalive: true }); } catch (e) { /* counting never breaks the page */ }
  }
  function flush() {
    Object.keys(shown).forEach(function (id) {
      if (sent[id]) return;
      if (!analytics()) return;
      sent[id] = true;
      send(shown[id], 'impression');
    });
  }
  function seen(box) {
    shown[box.getAttribute('data-cms-banner')] = box;
    flush();
  }
  var watch = 'IntersectionObserver' in window ? new IntersectionObserver(function (entries) {
    entries.forEach(function (e) { if (e.isIntersecting) { seen(e.target); watch.unobserve(e.target); } });
  }, { threshold: 0.5 }) : null;
  Array.prototype.forEach.call(boxes, function (box) {
    var id = box.getAttribute('data-cms-banner');
    if (closed[id] && closed[id] > Date.now()) { box.hidden = true; return; }
    if (watch) watch.observe(box); else seen(box);
    box.addEventListener('click', function (event) {
      var at = event.target;
      if (!at.closest) return;
      if (at.closest('[data-cms-close]')) {
        closed[id] = Date.now() + 24 * 3600 * 1000;
        try { localStorage.setItem('cms_closed', JSON.stringify(closed)); } catch (e) { /* private mode: it stays closed until the next page */ }
        send(box, 'close');
        box.hidden = true;
        return;
      }
      send(box, 'click');
      if (at.closest('[data-cms-terms]')) send(box, 'terms');
      else if (at.closest('[data-cms-link]')) send(box, 'link');
    });
  });
  document.addEventListener('cms-consent', flush);
})();

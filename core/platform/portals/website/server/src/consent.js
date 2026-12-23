(function () {
  var holder = document.querySelector('[data-cms-consent]');
  if (!holder) return;
  var site = holder.getAttribute('data-cms-consent');
  var api = holder.getAttribute('data-cms-api');
  var policy = holder.getAttribute('data-cms-policy');
  var share = (holder.getAttribute('data-cms-domain') || '').replace(/^\./, '');
  var message = holder.getAttribute('data-cms-message');
  var NAME = 'cms_consent';

  /** The choice kept in the cookie: v1.a1.m0.<id> (a1: analytics allowed, m0: marketing not). */
  function read() {
    var m = document.cookie.match(/(?:^|; )cms_consent=([^;]*)/);
    var p = m ? decodeURIComponent(m[1]).split('.') : [];
    if (p.length !== 4 || p[0] !== 'v1' || !/^[a-z0-9]{8,64}$/.test(p[3])) return null;
    return { analytics: p[1] === 'a1', marketing: p[2] === 'm1', id: p[3] };
  }
  function newId() {
    var bytes = new Uint8Array(12);
    if (window.crypto && crypto.getRandomValues) crypto.getRandomValues(bytes);
    else for (var i = 0; i < bytes.length; i += 1) bytes[i] = Math.floor(Math.random() * 256);
    return Array.prototype.map.call(bytes, function (b) { return ('0' + b.toString(16)).slice(-2); }).join('');
  }
  function sharing() {
    var h = location.hostname;
    return share && (h === share || h.slice(-share.length - 1) === '.' + share);
  }
  function forget(names) {
    var domains = ['', '; domain=' + location.hostname];
    if (sharing()) domains.push('; domain=.' + share);
    document.cookie.split(';').forEach(function (part) {
      var name = part.trim().split('=')[0];
      if (!names.some(function (n) { return name.indexOf(n) === 0; })) return;
      domains.forEach(function (d) { document.cookie = name + '=; path=/; max-age=0' + d; });
    });
  }
  function el(tag, props, children) {
    var node = document.createElement(tag);
    Object.keys(props || {}).forEach(function (k) { node[k] = props[k]; });
    (children || []).forEach(function (c) { node.appendChild(typeof c === 'string' ? document.createTextNode(c) : c); });
    return node;
  }

  /** Scripts the site marked with data-consent="analytics" or "marketing" (type="text/plain") start once that is allowed. */
  function start(choice) {
    Array.prototype.forEach.call(document.querySelectorAll('script[type="text/plain"][data-consent]'), function (old) {
      var kind = old.getAttribute('data-consent');
      if (old.getAttribute('data-started') || !choice[kind]) return;
      old.setAttribute('data-started', '1');
      var live = document.createElement('script');
      Array.prototype.forEach.call(old.attributes, function (a) {
        if (a.name !== 'type' && a.name !== 'data-consent' && a.name !== 'data-started') live.setAttribute(a.name, a.value);
      });
      live.text = old.text;
      old.parentNode.insertBefore(live, old.nextSibling);
    });
  }

  var panel = null;
  var analytics = el('input', { type: 'checkbox', id: 'cms-consent-analytics' });
  var marketing = el('input', { type: 'checkbox', id: 'cms-consent-marketing' });
  var choices = el('fieldset', { hidden: true }, [
    el('legend', { className: 'cms-consent-hidden', textContent: 'Your choices' }),
    el('label', {}, [el('input', { type: 'checkbox', checked: true, disabled: true }), el('span', {}, [el('strong', { textContent: 'Needed to run the site' }), ' Always on. Keeps the site working and remembers this choice.'])]),
    el('label', {}, [analytics, el('span', {}, [el('strong', { textContent: 'Analytics' }), ' Helps us see how the site is used, for example how often a banner is seen.'])]),
    el('label', {}, [marketing, el('span', {}, [el('strong', { textContent: 'Marketing' }), ' Lets us measure our own campaigns and show you relevant offers.'])]),
  ]);
  var accept = el('button', { type: 'button', className: 'cms-consent-main', textContent: 'Accept all' });
  var reject = el('button', { type: 'button', className: 'cms-consent-main', textContent: 'Reject all' });
  var custom = el('button', { type: 'button', className: 'cms-consent-other', textContent: 'Customise' });
  custom.setAttribute('aria-expanded', 'false');

  function save(kind, a, m) {
    var before = read();
    var id = before ? before.id : newId();
    var value = 'v1.a' + (a ? 1 : 0) + '.m' + (m ? 1 : 0) + '.' + id;
    var cookie = NAME + '=' + value + '; Max-Age=31536000; Path=/; SameSite=Lax' + (sharing() ? '; Domain=.' + share : '') + (location.protocol === 'https:' ? '; Secure' : '');
    document.cookie = cookie;
    var gone = (before && before.analytics && !a) || (before && before.marketing && !m);
    if (!a) forget(['_ga', '_gid', '_gat']);
    if (!m) forget(['_fbp', '_gcl']);
    try {
      fetch(api + '/consent', { method: 'POST', headers: { 'Content-Type': 'application/json' }, keepalive: true, body: JSON.stringify({ site: site, id: id, choice: kind, analytics: a, marketing: m }) });
    } catch (e) { /* the choice still holds in the browser */ }
    panel.hidden = true;
    var choice = { analytics: a, marketing: m };
    document.dispatchEvent(new CustomEvent('cms-consent', { detail: choice }));
    // A script that already ran cannot be taken back, so withdrawing starts the page again without it.
    if (gone) location.reload(); else start(choice);
  }

  function build() {
    var text = el('p', {}, [message || 'We use cookies to keep the site working. With your say-so we also use them to see how it is used and to measure our campaigns.']);
    if (policy) { text.appendChild(document.createTextNode(' ')); text.appendChild(el('a', { href: policy, textContent: 'Read our policy' })); }
    var title = el('h2', { id: 'cms-consent-title', textContent: 'Your privacy choices' });
    panel = el('section', { className: 'cms-consent', hidden: true }, [title, text, choices, el('div', { className: 'cms-consent-actions' }, [accept, reject, custom])]);
    panel.setAttribute('role', 'dialog');
    panel.setAttribute('aria-labelledby', 'cms-consent-title');
    document.body.appendChild(panel);
    accept.addEventListener('click', function () { save('accept-all', true, true); });
    reject.addEventListener('click', function () { save('reject-all', false, false); });
    custom.addEventListener('click', function () {
      if (choices.hidden) {
        choices.hidden = false;
        custom.textContent = 'Save my choices';
        custom.setAttribute('aria-expanded', 'true');
        analytics.focus();
        return;
      }
      save('custom', analytics.checked, marketing.checked);
    });
  }
  function open() {
    var now = read();
    analytics.checked = !!now && now.analytics;
    marketing.checked = !!now && now.marketing;
    panel.hidden = false;
    accept.focus();
  }

  build();
  document.addEventListener('click', function (event) {
    var at = event.target;
    if (at && at.closest && at.closest('[data-consent-open]')) { event.preventDefault(); open(); }
  });
  var now = read();
  if (now) start(now); else open();
})();

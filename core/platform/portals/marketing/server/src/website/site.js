/* Website campaigns: bars, pop-ups, corner cards, banners, full pages and seasonal looks, and what follows a short-link click.
 * Add it once: <script async src="https://…/api/p/<organization>/site.js"></script>
 * It keeps a random number for this browser, and none when the browser asks not to be followed. */
(function () {
  'use strict';
  var script = document.currentScript;
  if (!script || !script.src || window.dashMarketing) return;
  var base = script.src.replace(/site\.js.*$/, '');
  var nav = window.navigator;
  var priv = nav.globalPrivacyControl === true || nav.doNotTrack === '1';
  var HOUR = 3600000;
  var waiting = [];
  var open = [];
  /** Takes away what a seasonal look put on the page. */
  var undo = [];
  var still = Boolean(window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches);

  // ---- What the browser remembers ----

  function read(store, key) {
    try {
      return window[store].getItem('dm.' + key);
    } catch (e) {
      return null;
    }
  }
  function keep(store, key, value) {
    try {
      window[store].setItem('dm.' + key, String(value));
    } catch (e) {
      /* Storage is off: the message may show again. */
    }
  }
  function visitor() {
    if (priv) return '';
    var id = read('localStorage', 'v');
    if (!id) {
      var bytes = window.crypto.getRandomValues(new Uint8Array(12));
      id = Array.prototype.map.call(bytes, function (b) {
        return ('0' + b.toString(16)).slice(-2);
      }).join('');
      keep('localStorage', 'v', id);
    }
    return id;
  }

  // ---- Telling the portal ----

  function post(path, body) {
    return window.fetch(base + path, {
      method: 'POST',
      keepalive: true,
      credentials: 'omit',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body)
    });
  }
  function quiet() {}
  function tell(kind, item, variant) {
    post('web-events', {
      visitor: visitor(),
      page: location.pathname,
      events: [{ campaign: item ? item.id : '', variant: variant ? variant.id : '', kind: kind }]
    }).catch(quiet);
  }
  function safely(work) {
    return function (a) {
      try {
        return work(a);
      } catch (e) {
        tell('error');
        return undefined;
      }
    };
  }

  // ---- What came after a click on a short link ----

  function journey(kind, value) {
    var click = priv ? null : read('localStorage', 'click');
    if (!click) return;
    post('journeys', { click: click, kind: kind, page: location.pathname, value: value }).catch(quiet);
  }
  function arrived() {
    var click = new URLSearchParams(location.search).get('dlc');
    if (priv || !click || click === read('localStorage', 'click')) return;
    keep('localStorage', 'click', click);
    journey('visit');
  }

  // ---- What shows here ----

  function fits(patterns) {
    var here = location.pathname;
    return patterns.some(function (p) {
      return p.slice(-1) === '*' ? here.indexOf(p.slice(0, -1)) === 0 : here === p || here === p + '/';
    });
  }
  function small() {
    return window.innerWidth < 768;
  }
  function closed(item) {
    var at = read('localStorage', 'c.' + item.id);
    if (item.onceDone && read('localStorage', 'd.' + item.id)) return true;
    if (item.maxViews && Number(read('localStorage', 'n.' + item.id)) >= item.maxViews) return true;
    return at !== null && (item.againHours === 0 || Date.now() - Number(at) < item.againHours * HOUR);
  }
  /** The person did what the campaign is for. */
  function finished(item) {
    keep('localStorage', 'c.' + item.id, Date.now());
    if (item.onceDone) keep('localStorage', 'd.' + item.id, 1);
  }
  function shows(item) {
    return (
      (!item.pages.length || fits(item.pages)) &&
      !fits(item.exceptPages) &&
      (item.device === 'any' || item.device === (small() ? 'mobile' : 'desktop')) &&
      // A banner needs its place in the page.
      (item.kind !== 'banner' || Boolean(document.getElementById(item.place))) &&
      !closed(item)
    );
  }
  /** The version this browser keeps seeing. */
  function pick(item) {
    var known = read('localStorage', 'a.' + item.id);
    var same = item.variants.filter(function (v) {
      return v.id === known;
    })[0];
    if (same) return same;
    var sum = item.variants.reduce(function (n, v) {
      return n + v.weight;
    }, 0);
    var at = Math.random() * sum;
    var chosen = item.variants.filter(function (v) {
      at -= v.weight;
      return at < 0;
    })[0];
    keep('localStorage', 'a.' + item.id, chosen.id);
    return chosen;
  }

  // ---- Drawing ----

  function el(tag, style, text) {
    var e = document.createElement(tag);
    Object.keys(style).forEach(function (k) {
      e.style[k] = style[k];
    });
    if (text) e.textContent = text;
    return e;
  }
  /** Black or white, whichever is read more easily on a colour like #1a2b3c. */
  function ink(colour) {
    var n = parseInt(colour.slice(1), 16);
    var light = 0.299 * (n >> 16) + 0.587 * ((n >> 8) & 255) + 0.114 * (n & 255);
    return light > 140 ? '#111111' : '#ffffff';
  }
  function button(text, back, front) {
    var b = el('button', {
      minHeight: '44px', minWidth: '44px', padding: '0 18px', border: '0', borderRadius: '8px', cursor: 'pointer',
      font: 'inherit', fontWeight: '600', background: back, color: front
    }, text);
    b.type = 'button';
    return b;
  }
  function field(form, name, type, label, must) {
    var wrap = el('label', { display: 'block', margin: '10px 0 0', fontSize: '14px' }, label);
    var input = el(type === 'textarea' ? 'textarea' : 'input', {
      display: 'block', width: '100%', boxSizing: 'border-box', minHeight: '44px', marginTop: '4px', padding: '8px 10px',
      border: '1px solid #767676', borderRadius: '8px', font: 'inherit', color: '#111111', background: '#ffffff'
    });
    if (type === 'textarea') {
      input.rows = 3;
      input.maxLength = 2000;
    } else {
      input.type = type;
      input.autocomplete = { name: 'name', email: 'email', tel: 'tel' }[type === 'text' ? 'name' : type];
    }
    input.name = name;
    input.required = must;
    wrap.appendChild(input);
    form.appendChild(wrap);
    return input;
  }

  // ---- What a seasonal look does besides its colour ----

  /** A layer over the page nobody can press or hears of. */
  function layer(style) {
    var all = el('div', Object.assign({ position: 'fixed', left: '0', right: '0', top: '0', pointerEvents: 'none', zIndex: '2147481000' }, style));
    all.setAttribute('aria-hidden', 'true');
    all.setAttribute('data-dash-effect', '');
    document.body.appendChild(all);
    undo.push(function () {
      all.remove();
    });
    return all;
  }
  function lights(accent) {
    var all = layer({ display: 'flex', justifyContent: 'space-around' });
    for (var n = 0; n < 24; n += 1) {
      var colour = [accent, '#f9a825', '#2e7d32', '#1565c0'][n % 4];
      var bulb = el('span', { width: '10px', height: '14px', borderRadius: '50%', background: colour, boxShadow: '0 0 8px ' + colour });
      if (!still && bulb.animate) bulb.animate([{ opacity: 1 }, { opacity: 0.35 }, { opacity: 1 }], { duration: 2000, delay: (n % 4) * 500, iterations: Infinity });
      all.appendChild(bulb);
    }
  }
  /** Once a visit, and never for people who asked for less movement. */
  function confetti(accent) {
    if (still || !document.body.animate || read('sessionStorage', 'confetti')) return;
    keep('sessionStorage', 'confetti', 1);
    var all = layer({ bottom: '0', overflow: 'hidden' });
    for (var n = 0; n < 60; n += 1) {
      var piece = el('span', { position: 'absolute', top: '-16px', left: Math.random() * 100 + '%', width: '8px', height: '12px', background: [accent, '#f9a825', '#2e7d32', '#1565c0'][n % 4] });
      all.appendChild(piece);
      piece.animate([{ transform: 'none' }, { transform: 'translateY(105vh) rotate(' + (360 + Math.random() * 360) + 'deg)' }], { duration: 2500 + Math.random() * 2000, fill: 'forwards' });
    }
    setTimeout(function () {
      all.remove();
    }, 5000);
  }
  function season(item) {
    document.documentElement.style.setProperty('--brand-accent', item.accent);
    if (item.effect === 'lights') lights(item.accent);
    if (item.effect === 'confetti') confetti(item.accent);
    if (!item.logo) return;
    Array.prototype.forEach.call(document.querySelectorAll('img[data-dash-logo]'), function (logo) {
      var was = logo.getAttribute('src');
      logo.src = item.logo;
      undo.push(function () {
        logo.setAttribute('src', was);
      });
    });
  }

  /** The time that is left, like 2 days 03:04:05. */
  function left(until) {
    var s = Math.max(0, Math.floor((Date.parse(until) - Date.now()) / 1000));
    var two = function (n) {
      return ('0' + n).slice(-2);
    };
    var days = Math.floor(s / 86400);
    var clock = [Math.floor(s / 3600) % 24, Math.floor(s / 60) % 60, s % 60].map(two).join(':');
    return days ? days + (days === 1 ? ' day ' : ' days ') + clock : clock;
  }

  function draw(item) {
    var v = pick(item);
    if (item.maxViews) keep('localStorage', 'n.' + item.id, Number(read('localStorage', 'n.' + item.id)) + 1);
    if (item.kind === 'look') {
      season(item);
      if (!v.title && !v.text) {
        tell('view', item, v);
        return;
      }
    }
    var look = item.kind === 'look';
    var bottom = item.kind === 'bottom';
    var bar = item.kind === 'bar' || bottom || look;
    var banner = item.kind === 'banner';
    var full = item.kind === 'page';
    // Takes the focus until it is closed.
    var popup = item.kind === 'popup' || full;
    var back = v.background || (look ? item.accent : bar ? '#111111' : '#ffffff');
    var front = v.color || ink(back);
    var before = document.activeElement;
    var box = el('div', {
      background: back, color: front, boxSizing: 'border-box', font: '16px/1.45 system-ui, sans-serif', position: 'relative'
    });
    var shell = box;
    box.setAttribute('aria-label', v.title || v.text);
    if (bar) {
      box.setAttribute('role', 'region');
      Object.assign(box.style, {
        display: 'flex', flexWrap: 'wrap', gap: '8px 16px', alignItems: 'center', justifyContent: 'center', width: '100%',
        padding: '8px 60px 8px 16px'
      });
      if (bottom) Object.assign(box.style, { position: 'fixed', left: '0', right: '0', bottom: '0', zIndex: '2147481500', boxShadow: '0 -4px 20px rgba(0,0,0,.25)' });
    } else if (banner) {
      box.setAttribute('role', 'region');
      Object.assign(box.style, { width: '100%', padding: '24px', borderRadius: '14px' });
    } else {
      box.setAttribute('role', 'dialog');
      Object.assign(box.style, {
        width: popup ? 'min(440px, calc(100vw - 32px))' : 'min(340px, calc(100vw - 32px))', maxHeight: 'calc(100vh - 32px)',
        overflow: 'auto', padding: '20px', borderRadius: '14px', boxShadow: '0 12px 40px rgba(0,0,0,.35)'
      });
      if (full) Object.assign(box.style, { width: 'min(720px, 100vw)', textAlign: 'center', boxShadow: 'none' });
      shell = el('div', popup ? {
        position: 'fixed', inset: '0', zIndex: '2147483000', display: 'flex', alignItems: 'center', justifyContent: 'center',
        background: full ? back : 'rgba(0,0,0,.55)'
      } : { position: 'fixed', right: '16px', bottom: '16px', zIndex: '2147482000' });
      shell.appendChild(box);
      if (popup) box.setAttribute('aria-modal', 'true');
    }
    shell.setAttribute('data-dash-campaign', item.id);

    var clock;
    function away() {
      clearInterval(clock);
      document.removeEventListener('keydown', keys);
      if (shell.parentNode) shell.parentNode.removeChild(shell);
      open = open.filter(function (o) {
        return o.away !== away;
      });
    }
    function close() {
      keep('localStorage', 'c.' + item.id, Date.now());
      tell('close', item, v);
      away();
      if (popup && before && before.focus) before.focus();
    }
    function keys(e) {
      if (e.key === 'Escape') close();
      if (e.key !== 'Tab') return;
      var all = box.querySelectorAll('a, button, input, textarea, video');
      var last = all[all.length - 1];
      if (e.shiftKey && document.activeElement === all[0]) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        all[0].focus();
      }
    }

    var x = button('×', 'transparent', front);
    x.setAttribute('aria-label', 'Close');
    Object.assign(x.style, { position: 'absolute', top: bar ? '2px' : '6px', right: '6px', padding: '0', fontSize: '24px' });
    x.addEventListener('click', close);
    box.appendChild(x);
    if (v.image) {
      var img = el('img', bar ? { height: '32px' } : { display: 'block', width: '100%', borderRadius: '10px', margin: '0 0 12px' });
      img.alt = '';
      img.src = v.image;
      box.appendChild(img);
    }
    if (v.video && !bar) {
      var film = el('video', { display: 'block', width: '100%', borderRadius: '10px', margin: '0 0 12px' });
      film.controls = true;
      film.muted = true;
      film.playsInline = true;
      film.loop = true;
      film.autoplay = !still;
      film.src = v.video;
      box.appendChild(film);
    }
    if (v.title) box.appendChild(el('strong', { display: 'block', fontSize: bar ? '16px' : '20px', paddingRight: bar ? '0' : '36px' }, v.title));
    if (v.text) box.appendChild(el(bar ? 'span' : 'p', bar ? {} : { margin: '8px 0 0' }, v.text));
    var time = item.until && el(bar ? 'span' : 'p', { margin: bar ? '0' : '10px 0 0', fontSize: bar ? '16px' : '24px', fontWeight: '700', fontVariantNumeric: 'tabular-nums' }, left(item.until));
    if (time) {
      time.setAttribute('role', 'timer');
      box.appendChild(time);
    }
    if (item.form.on) box.appendChild(ask(item, v, front, back, close));
    else if (v.buttonLink) {
      var a = el('a', {
        display: 'inline-flex', alignItems: 'center', minHeight: '44px', padding: '0 18px', marginTop: bar ? '0' : '14px',
        borderRadius: '8px', background: front, color: back, fontWeight: '600', textDecoration: 'none'
      }, v.buttonLabel);
      a.href = v.buttonLink;
      a.addEventListener('click', function () {
        tell('click', item, v);
        finished(item);
      });
      box.appendChild(a);
    }

    if (banner) document.getElementById(item.place).appendChild(shell);
    else if (bar && !bottom) document.body.insertBefore(shell, document.body.firstChild);
    else document.body.appendChild(shell);
    if (popup) {
      document.addEventListener('keydown', keys);
      x.focus();
    }
    open.push({ id: item.id, kind: item.kind, away: away });
    if (time) {
      clock = setInterval(function () {
        time.textContent = left(item.until);
        if (Date.parse(item.until) <= Date.now()) away();
      }, 1000);
    }
    tell('view', item, v);
  }

  function ask(item, v, front, back, close) {
    var f = el('form', { margin: '6px 0 0' });
    var name = item.form.askName && field(f, 'name', 'text', 'Your name', true);
    var email = field(f, 'email', 'email', 'Your email', true);
    var phone = item.form.askPhone && field(f, 'phone', 'tel', 'Your phone', true);
    var message = item.form.askMessage && field(f, 'message', 'textarea', 'Your message (optional)', false);
    // People do not see this one; a machine fills it in.
    var trap = el('input', { position: 'absolute', left: '-9999px' });
    trap.name = 'website';
    trap.tabIndex = -1;
    trap.setAttribute('aria-hidden', 'true');
    f.appendChild(trap);
    var agree = el('label', { display: 'flex', gap: '10px', alignItems: 'flex-start', margin: '12px 0', fontSize: '14px' });
    var tick = el('input', { width: '22px', height: '22px', flex: 'none', margin: '0' });
    tick.type = 'checkbox';
    tick.required = true;
    agree.appendChild(tick);
    agree.appendChild(el('span', {}, item.form.consent));
    f.appendChild(agree);
    var send = button(v.buttonLabel || 'Send', front, back);
    send.type = 'submit';
    var note = el('p', { margin: '10px 0 0' });
    note.setAttribute('role', 'status');
    f.appendChild(send);
    f.appendChild(note);
    f.addEventListener('submit', function (e) {
      e.preventDefault();
      send.disabled = true;
      note.textContent = '';
      post('web-leads', {
        campaign: item.id, variant: v.id, page: location.pathname, name: name ? name.value : '', email: email.value,
        phone: phone ? phone.value : '', message: message ? message.value : '', consent: tick.checked, website: trap.value
      }).then(function (r) {
        return r.json().then(function (b) {
          if (!r.ok) throw new Error(Object.values(b.fields || {})[0] || b.error || 'It was not sent. Try again.');
          finished(item);
          journey('lead');
          var done = button('Close', front, back);
          done.addEventListener('click', close);
          f.replaceChildren(el('p', { margin: '12px 0' }, b.thanks || 'Thank you.'), done);
          done.focus();
        });
      }).catch(function (err) {
        send.disabled = false;
        note.textContent = err.message;
      });
    });
    return f;
  }

  // ---- When it shows ----

  function plan(item, max) {
    var counted = item.kind === 'popup' || item.kind === 'card' || item.kind === 'page';
    var off = quiet;
    var done = false;
    var go = safely(function () {
      var seen = Number(read('sessionStorage', 'n')) || 0;
      if (done || (counted && seen >= max)) return;
      done = true;
      off();
      if (counted) keep('sessionStorage', 'n', seen + 1);
      draw(item);
    });
    var trigger = item.trigger;
    var wait = item.triggerValue;
    // A phone has no pointer that leaves the page: it waits half a minute instead.
    if (trigger === 'exit' && small()) {
      trigger = 'delay';
      wait = 30;
    }
    if (trigger === 'delay') {
      var timer = setTimeout(go, wait * 1000);
      off = function () {
        clearTimeout(timer);
      };
    } else if (trigger === 'scroll') {
      var look = function () {
        var room = document.documentElement.scrollHeight - window.innerHeight;
        if (room <= 0 || (window.scrollY / room) * 100 >= wait) go();
      };
      window.addEventListener('scroll', look, { passive: true });
      off = function () {
        window.removeEventListener('scroll', look);
      };
    } else if (trigger === 'exit') {
      var leaves = function (e) {
        if (e.clientY <= 0) go();
      };
      document.documentElement.addEventListener('mouseleave', leaves);
      off = function () {
        document.documentElement.removeEventListener('mouseleave', leaves);
      };
    } else {
      go();
    }
    waiting.push(function () {
      off();
    });
  }

  /** Looks again at what fits this page: after a page change without a reload. */
  function refresh() {
    waiting.forEach(function (stop) {
      stop();
    });
    waiting = [];
    open.slice().forEach(function (o) {
      o.away();
    });
    undo.splice(0).forEach(function (back) {
      back();
    });
    document.documentElement.style.removeProperty('--brand-accent');
    return window.fetch(base + 'web-campaigns', { credentials: 'omit' }).then(function (r) {
      return r.ok ? r.json() : { items: [] };
    }).then(safely(function (b) {
      var kinds = {};
      b.items.forEach(function (item) {
        // One a place; each banner may have a place of its own.
        var slot = item.kind + ' ' + (item.place || '');
        if (kinds[slot] || !shows(item)) return;
        kinds[slot] = true;
        plan(item, b.maxPerVisit);
      });
    })).catch(quiet);
  }

  window.dashMarketing = {
    refresh: refresh,
    /** Tells what came of a click: track('signup'), track('order', { value: 1200 }). */
    track: function (kind, more) {
      journey(kind, more && more.value);
    }
  };
  function start() {
    arrived();
    refresh();
    window.addEventListener('popstate', refresh);
  }
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start);
})();

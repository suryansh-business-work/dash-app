/* The visitor's own choice of language is kept for a year, and opened again on the next visit. */
(function () {
  var box = document.querySelector('[data-cms-languages]');
  if (!box) return;
  var links = Array.prototype.slice.call(box.querySelectorAll('a[data-market]'));
  var read = function () {
    try { return (document.cookie.match(/(?:^|; )cms_market=([a-z-]+)/) || [])[1]; } catch (e) { return undefined; }
  };
  links.forEach(function (a) {
    a.addEventListener('click', function () {
      try { document.cookie = 'cms_market=' + a.getAttribute('data-market') + ';path=/;max-age=31536000;samesite=lax'; } catch (e) { /* A visitor who allows no cookies is not remembered. */ }
    });
  });
  // Only who comes from outside to an address without a language is sent on: a link inside the site is followed.
  if (box.getAttribute('data-cms-languages') !== 'main' || document.referrer.indexOf(location.origin + '/') === 0) return;
  var chosen = read();
  links.forEach(function (a) {
    if (chosen && chosen !== 'main' && a.getAttribute('data-market') === chosen) location.replace(a.getAttribute('href') + location.search + location.hash);
  });
})();

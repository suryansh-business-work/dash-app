(function () {
  // Puts the captions of each video on its player: the first language shows while the video plays without sound.
  Array.prototype.forEach.call(document.querySelectorAll('video[data-cms-captions]'), function (video) {
    var list;
    try { list = JSON.parse(video.getAttribute('data-cms-captions')); } catch (e) { return; }
    list.forEach(function (c, i) {
      fetch(c.src)
        .then(function (r) { return r.ok ? r.json() : { cues: [] }; })
        .then(function (body) {
          var track = video.addTextTrack('subtitles', c.label, c.lang);
          (body.cues || []).forEach(function (q) { track.addCue(new VTTCue(q.start / 1000, q.end / 1000, q.text)); });
          track.mode = i === 0 && video.muted ? 'showing' : 'hidden';
        })
        .catch(function () {});
    });
  });
})();

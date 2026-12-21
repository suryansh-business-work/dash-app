"""Whisper gives the timing, script.json gives the words. Writes src/captions.json and public/captions.srt."""
import difflib
import json
import re
import subprocess
from pathlib import Path

import numpy as np
from faster_whisper import WhisperModel

ROOT = Path.cwd()  # the video's folder


def audio(path):
    raw = subprocess.run(
        ['ffmpeg', '-v', 'error', '-i', str(path), '-f', 's16le', '-ac', '1', '-ar', '16000', '-'],
        check=True, capture_output=True,
    ).stdout
    return np.frombuffer(raw, dtype=np.int16).astype(np.float32) / 32768


def norm(word):
    return re.sub(r'[^a-z0-9]', '', word.lower())


def stamp(t):
    ms = round(t * 1000)
    return f'{ms // 3600000:02}:{ms // 60000 % 60:02}:{ms // 1000 % 60:02},{ms % 1000:03}'


model = WhisperModel('small.en', device='cpu', compute_type='int8')
script = json.loads((ROOT / 'script.json').read_text(encoding='utf-8'))
lines, duration = script['lines'], script['duration']
cues = []
for n, line in enumerate(lines):
    heard = [w for s in model.transcribe(audio(ROOT / f'public/vo/{n:02}.mp3'), word_timestamps=True)[0] for w in s.words]
    words = line['text'].replace('DashApp dot cloud.', 'DashApp.cloud.').split()
    times = [None] * len(words)
    match = difflib.SequenceMatcher(a=[norm(w) for w in words], b=[norm(w.word) for w in heard], autojunk=False)
    for block in match.get_matching_blocks():
        for k in range(block.size):
            times[block.a + k] = (heard[block.b + k].start, heard[block.b + k].end)
    matched = sum(t is not None for t in times)
    # Words Whisper spelled differently are spread over the gap between their matched neighbours.
    i = 0
    while i < len(words):
        if times[i] is None:
            j = i
            while j < len(words) and times[j] is None:
                j += 1
            lo = times[i - 1][1] if i else heard[0].start
            hi = times[j][0] if j < len(words) else heard[-1].end
            step = max(hi - lo, 0.1) / (j - i)
            for k in range(i, j):
                times[k] = (lo + step * (k - i), lo + step * (k - i + 1))
            i = j
        i += 1
    at = line['at']
    timed = [{'w': w, 's': round(at + a, 3), 'e': round(at + b, 3)} for w, (a, b) in zip(words, times)]
    end = timed[-1]['e']
    following = lines[n + 1]['at'] if n + 1 < len(lines) else duration
    print(f"{n:02} {at:5.1f}-{end:5.1f} {matched}/{len(words)}" + ('  OVERLAP' if end > following else ''))
    cues.append({'s': timed[0]['s'], 'e': end, 'words': timed})

(ROOT / 'src/captions.json').write_text(json.dumps(cues, indent=1), encoding='utf-8')
srt = []
for n, cue in enumerate(cues):
    stop = min(cue['e'] + 0.3, cues[n + 1]['s'] if n + 1 < len(cues) else duration)
    srt.append(f"{n + 1}\n{stamp(cue['s'])} --> {stamp(stop)}\n{' '.join(w['w'] for w in cue['words'])}\n")
(ROOT / 'public/captions.srt').write_text('\n'.join(srt), encoding='utf-8')

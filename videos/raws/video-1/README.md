# DashApp video 1: "Don't Trust the Demo. Trust the Evidence."

90 s, 1920 x 1080, 30 fps. Output is in `../../outputs/video-1/`. Motion style follows `../../reference/video-1/ref-1.mp4`; no footage, art or audio from it is used.

| Tool | Does |
| --- | --- |
| Edge TTS (`en-US-AndrewNeural`) | Voiceover, one file per line of `script.json` |
| Whisper (faster-whisper) | Word timings for the burned-in captions and the `.srt` |
| Remotion (`src/`) | Scenes 0-78 s and captions |
| HyperFrames (`hyperframes/finale/`) | Finale 78-90 s |
| FFmpeg (`scripts/mix.mjs`) | Voice and music mix at -14 LUFS, final mux, thumbnail |
| `scripts/music.mjs` | Original soundtrack synthesized in code |

Needs Node 22.19+, FFmpeg and uv.

```sh
(cd .. && npm ci)   # one install for every video, in raws/
npm run voice      # after changing script.json
npm run captions
npm run music
npm run finale
npm run render
npm run mix
```

For the 9:16 reel (same voice and music), run `npm run finale:reel`, `npm run render:reel` and `npm run mix:reel`. Scenes pick their layout with `useReel()`.

`npm run studio` previews the Remotion scenes (run `finale` first). The mock screens use made-up data and say "Illustrative data" where numbers appear.

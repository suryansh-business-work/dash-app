# Videos

`raws/` holds the projects. `outputs/` (the finished files) and `reference/` (style references) are not in git. Run `npm install` once in
`raws/`; each video is then built from its own folder (`raws/video-1/README.md` lists the tools).

| Video | What | Output |
| --- | --- | --- |
| video-1 | "Don't trust the demo. Trust the evidence." 90 s, 16:9 and 9:16 | `outputs/video-1/` |
| video-2 | All 27 portals by group, how an AI app connects over MCP, an illustrated chat walkthrough. 148 s | `outputs/video-2/` |
| video-3 | A client story for people new to DashApp: Asha's bakery, from idea to a running business. English, 81 s | `outputs/video-3/` |

The build order in a video's folder: `npm run voice`, `captions`, `music`, `render`, `mix`; for the website copy
`npm run render:web`, then `mix:web`.

Video 3 keeps its lines in `beats.json`: `voice` writes `script.json` from them, and the scenes take their times from it,
so a changed line needs no change to the picture. Its people and figures are made up and labeled as sample data.

## The home page films

The website shows video 3 first, then 1 and 2. It plays `core/dashapp/website/public/media/`: per film an `.mp4` (no burned-in captions), `.vtt`, `.srt` and a
`.jpg` poster. After a new web render, copy them there:

```sh
cd videos/outputs
media=../../core/dashapp/website/public/media
for v in video-1 video-2 video-3; do
  cp $v/dashapp-$v-web.mp4 $media/dashapp-$v.mp4
  cp $v/dashapp-$v.vtt $v/dashapp-$v.srt $media/
done
ffmpeg -y -i video-1/thumbnail-web.png -q:v 3 $media/dashapp-video-1.jpg
ffmpeg -y -ss 15 -i $media/dashapp-video-2.mp4 -frames:v 1 -q:v 3 $media/dashapp-video-2.jpg
ffmpeg -y -ss 2.4 -i $media/dashapp-video-3.mp4 -frames:v 1 -q:v 3 $media/dashapp-video-3.jpg
```

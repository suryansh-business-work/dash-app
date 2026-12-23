# Reel renderer (`worker-reel-render`)

A worker of the platform: no web page, no port, no host. It turns Marketing's reel export jobs into video files.

1. It hears `marketing.reel-exports.created` on RabbitMQ (queue `reel-render`, `portal_engine::workers::serve`). The event
   carries the job's id and organization, not its timeline.
2. It reads the job with its timeline from Marketing's internal route `GET /api/internal/reel-exports/{org}/{job}`, as the
   person who asked for the export (`Authorization: Bearer <INTERNAL_TOKEN>`, `x-internal-service: reel-render`,
   `x-internal-actor`). A job that is no longer queued or rendering is left alone, so hearing it twice makes no second video.
3. It fetches the media of the video and sound tracks, only from this platform's own files: an address on a portal's host
   (`PUBLIC_URL_PATTERN`) is fetched from that portal inside the network (`PRIVATE_URL_PATTERN`); any other address fails the
   job with "put it in Uploads". At most `MAX_MEDIA_MB` a file.
4. It builds one FFmpeg command from the timeline (`src/plan.rs`, a pure function): a black picture of the aspect and
   resolution asked for; video clips trimmed, filling the frame (cropped at the edges) and placed at their time; pictures held for their duration;
   texts drawn at their place, size and colour (`drawtext`, one line at a time, never expanded); the subtitle cues burnt in
   when the job asks for them; and the sounds of the clips and the audio track delayed to their time, at their volume, mixed
   and cut to the length of the reel. mp4 is H.264 and AAC, webm VP9 and Opus.
5. It runs FFmpeg (`RENDER_THREADS` threads, at most `RENDER_LIMIT_MINUTES`), keeps the file in Uploads through its upload in
   parts as the same person, and reports `reel-render.exports.updated` (`{ id, status, progress, fileUrl, error }`):
   `rendering` with a percentage as it goes, then `done` with the file's address or `failed` with why. Marketing applies it.

## Settings (`platform/reel-render.env`, written by deploy.sh)

| Name | Default | |
| --- | --- | --- |
| `AMQP_URL` | (needed) | RabbitMQ as the user `reel-render`, which may publish only `reel-render.*` |
| `INTERNAL_TOKEN` | (needed) | at least 24 characters; Marketing and Uploads get the same one |
| `PUBLIC_URL_PATTERN` | `https://{id}.dashapp.cloud` | a portal's public address |
| `PRIVATE_URL_PATTERN` | `http://portal-{id}:8080` | the same portal inside the network |
| `FFMPEG`, `FFPROBE` | `ffmpeg`, `ffprobe` | |
| `REEL_FONT` | DejaVu Sans Bold | the font of texts and subtitles |
| `WORK_DIR` | `/work` in the image | one folder per job, removed when it ends |
| `RENDER_THREADS`, `RENDER_LIMIT_MINUTES`, `MAX_MEDIA_MB` | 2, 60, 500 | |

## Build and test

```sh
cargo test -p worker-reel-render          # from core/platform; the jobs that make real videos need ffmpeg on the PATH
docker build -f workers/reel-render/Dockerfile -t dashapp-worker-reel-render .
```

The tests cover the command builder piece by piece, and whole jobs against stand-ins for Marketing and Uploads: finished or
unknown jobs, media from outside the platform or too big, Uploads refusing, FFmpeg missing, too slow or failing, and real
videos (mp4 with every kind of clip, webm) checked with ffprobe. Without FFmpeg those few are skipped; CI installs it.

// FFmpeg: place each voice line at its time, duck the music under it, normalise to -14 LUFS and mux with the picture.
import {execFileSync, spawnSync} from 'node:child_process';
import {copyFileSync, mkdirSync, readFileSync} from 'node:fs';

// Runs from a video's folder; script.json names it, so every video uses this one mixer.
const {lines, duration, name = 'video-1'} = JSON.parse(readFileSync('script.json', 'utf8'));
const out = `../../outputs/${name}`;
mkdirSync(out, {recursive: true});

const inputs = lines.flatMap((_, i) => ['-i', `public/vo/${String(i).padStart(2, '0')}.mp3`]);
const voices = lines.map((l, i) => `[${i}:a]aresample=48000,adelay=${Math.round(l.at * 1000)}:all=1,apad=whole_dur=${duration},atrim=0:${duration}[v${i}]`);
// Every voice is padded to the whole length first: clips ending one by one left gaps in the timestamps.
// Two runs: the voice to a file, then the music ducked under it. In one graph FFmpeg can cut the mix short or never end.
const voice = [
  ...voices,
  `${lines.map((_, i) => `[v${i}]`).join('')}amix=inputs=${lines.length}:normalize=0,highpass=f=70,` +
    `acompressor=threshold=-20dB:ratio=3:attack=8:release=160:makeup=2,aformat=channel_layouts=stereo[voice]`,
].join(';');
execFileSync('ffmpeg', ['-v', 'error', '-y', ...inputs, '-filter_complex', voice, '-map', '[voice]', 'out/voice.wav'], {stdio: 'inherit'});
const duck = [
  '[0:a]asplit=2[voice][key]',
  '[1:a]volume=0.55[bed]',
  '[bed][key]sidechaincompress=threshold=0.03:ratio=5:attack=15:release=350[ducked]',
  `[voice][ducked]amix=inputs=2:normalize=0,atrim=0:${duration}[mix]`,
].join(';');
execFileSync('ffmpeg', ['-v', 'error', '-y', '-i', 'out/voice.wav', '-i', 'out/music.wav', '-filter_complex', duck, '-map', '[mix]', 'out/mix.wav'], {stdio: 'inherit'});

// Two-pass loudness normalisation: measure, then apply with the measured values.
const target = 'loudnorm=I=-14:TP=-1.5:LRA=11';
const probe = spawnSync('ffmpeg', ['-i', 'out/mix.wav', '-af', `${target}:print_format=json`, '-f', 'null', '-'], {encoding: 'utf8'});
const m = JSON.parse(probe.stderr.match(/\{[^{}]*\}/g).at(-1));
const filter = `${target}:measured_I=${m.input_i}:measured_TP=${m.input_tp}:measured_LRA=${m.input_lra}:measured_thresh=${m.input_thresh}:offset=${m.target_offset}:linear=true,aresample=48000`;

// `node scripts/mix.mjs reel` muxes the same audio with the 9:16 picture.
const variant = process.argv[2];
const suffix = variant === 'reel' ? '-reel' : variant === 'web' ? '-web' : '';
const video = `${out}/dashapp-${name}${suffix}.mp4`;
// The website copy is smaller: re-encoded, with a lighter audio track. Its captions go beside it as WebVTT.
const picture = variant === 'web' ? ['-c:v', 'libx264', '-preset', 'slow', '-crf', '27', '-pix_fmt', 'yuv420p'] : ['-c:v', 'copy'];
execFileSync('ffmpeg', ['-v', 'error', '-y', '-i', `out/picture${suffix}.mp4`, '-i', 'out/mix.wav', '-map', '0:v', '-map', '1:a', ...picture,
  '-af', filter, '-c:a', 'aac', '-b:a', variant === 'web' ? '128k' : '256k', '-t', String(duration), '-movflags', '+faststart', video], {stdio: 'inherit'});
execFileSync('ffmpeg', ['-v', 'error', '-y', '-ss', String(duration - 1), '-i', video, '-frames:v', '1', `${out}/thumbnail${suffix}.png`], {stdio: 'inherit'});
copyFileSync('public/captions.srt', `${out}/dashapp-${name}.srt`);
execFileSync('ffmpeg', ['-v', 'error', '-y', '-i', 'public/captions.srt', `${out}/dashapp-${name}.vtt`], {stdio: 'inherit'});
console.log('Wrote', video);

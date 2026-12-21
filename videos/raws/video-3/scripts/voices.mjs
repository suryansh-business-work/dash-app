// One voice file per line of beats.json, then script.json with each line starting when the one before has been said.
import {execFileSync} from 'node:child_process';
import {mkdirSync, readFileSync, writeFileSync} from 'node:fs';

const {voice, rate, beats} = JSON.parse(readFileSync('beats.json', 'utf8'));
mkdirSync('public/vo', {recursive: true});

const length = (file) => Number(execFileSync('ffprobe', ['-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', file], {encoding: 'utf8'}));

let next = 0.5;
let scene = beats[0].scene;
const lines = beats.map((beat, i) => {
  const file = `public/vo/${String(i).padStart(2, '0')}.mp3`;
  // The free service sometimes drops a connection, so try a few times.
  for (let attempt = 1; ; attempt++) {
    try {
      execFileSync('uvx', ['edge-tts', '--voice', voice, `--rate=+${rate}%`, '--text', beat.say ?? beat.text, '--write-media', file], {stdio: 'pipe'});
      break;
    } catch (error) {
      if (attempt === 5) throw error;
    }
  }
  // A new scene gets a breath. The file ends with silence, which is not speech to wait for.
  if (beat.scene !== scene) next += 0.6;
  scene = beat.scene;
  const at = Math.round(next * 10) / 10;
  const spoken = length(file) - 0.7;
  next = at + spoken + 0.45 + (beat.hold ?? 0); // hold: time to read what the picture shows
  console.log(String(i).padStart(2, '0'), at.toFixed(1).padStart(6), spoken.toFixed(1), beat.scene, beat.text);
  return {at, scene: beat.scene, text: beat.text};
});
const duration = Math.ceil(next + 2.2);
writeFileSync('script.json', `${JSON.stringify({name: 'video-3', duration, lines}, null, 1)}\n`);
console.log('duration', duration);

// Edge TTS: one mp3 per script line, so each sentence starts exactly when its picture does.
import {execFileSync} from 'node:child_process';
import {readFileSync, mkdirSync} from 'node:fs';

const {voice, rate, lines} = JSON.parse(readFileSync('script.json', 'utf8'));
mkdirSync('public/vo', {recursive: true});

for (const [i, line] of lines.entries()) {
  const file = `public/vo/${String(i).padStart(2, '0')}.mp3`;
  // The free service sometimes drops a connection, so try a few times.
  for (let attempt = 1; ; attempt++) {
    try {
      execFileSync('uvx', ['edge-tts', '--voice', voice, `--rate=+${line.rate ?? rate}%`, '--text', line.say ?? line.text, '--write-media', file], {stdio: 'pipe'});
      break;
    } catch (error) {
      if (attempt === 5) throw error;
    }
  }
  console.log(file, line.text);
}

/** The short sounds of chat, made in the browser. */

const NOTES = { message: [660, 880], ring: [523, 659, 784] } as const;
const NOTE_S = 0.12;

/** Plays a sound. A browser that nobody touched yet stays silent, which is no failure. */
export function chime(kind: keyof typeof NOTES): void {
  if (typeof AudioContext === 'undefined') return;
  const context = new AudioContext();
  const quiet = context.createGain();
  quiet.gain.value = 0.1;
  quiet.connect(context.destination);
  NOTES[kind].forEach((pitch, i) => {
    const tone = context.createOscillator();
    tone.frequency.value = pitch;
    tone.connect(quiet);
    tone.start(context.currentTime + i * NOTE_S);
    tone.stop(context.currentTime + (i + 1) * NOTE_S);
  });
  setTimeout(() => void context.close(), NOTES[kind].length * NOTE_S * 1000 + 200);
}

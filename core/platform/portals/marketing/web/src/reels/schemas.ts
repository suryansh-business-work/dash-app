/** The reel studio's forms: the limits and messages the Marketing server keeps to, so a request it would refuse is caught first. */
import { rules, y } from '@dashapp/platform-ui';

const shape = () => y.string().required('Pick a shape');
const seconds = (label: string, max: number) => y.number().typeError(`Enter ${label} in seconds`).min(0, `${label} cannot be negative`).max(max, `At most ${max} seconds`).required(`Enter ${label}`);

export const newReelSchema = y.object({
  name: rules.text(80).required('Give the reel a name'), aspect: shape(), platform: rules.text(20), caption: rules.text(5000),
});
export const aiSchema = y.object({
  prompt: rules.text(2000).required('Say what the reel is about'), aspect: shape(), platform: rules.text(20),
  seconds: rules.whole(5, 180),
});
export const renameSchema = y.object({ name: rules.text(80).required('Give the reel a name') });
export const captionSchema = y.object({ platform: rules.text(20), caption: rules.text(5000) });
export const linkPostSchema = y.object({ post: y.string().default('') });
export const urlSchema = y.object({
  url: rules.url().required('Give the address of the file').matches(/^https:/, 'Use an address that starts with https://'), name: rules.text(120),
});
export const stockSchema = y.object({ query: rules.text(200).required('Say what you look for'), kind: y.string().required('Pick photos or videos') });
export const voiceSchema = y.object({ script: rules.text(5000).required('Write what the voice says'), wpm: rules.whole(60, 260) });
export const speakSchema = y.object({
  voice: y.string().required('Pick a voice'),
  speed: y.number().typeError('Enter a speed from 0.5 to 2').min(0.5, 'From 0.5 to 2').max(2, 'From 0.5 to 2').required('Enter a speed'),
});
export const pictureSchema = y.object({ prompt: rules.text(4000).required('Say what the picture shows'), shape: y.string().default('') });
export const chatSchema = y.object({ message: rules.text(2000).required('Say what to change') });
export const exportSchema = y.object({
  format: y.string().required('Pick a file type'), resolution: y.string().required('Pick a size'), subtitles: y.boolean().default(true),
});
export const variantSchema = y.object({ label: rules.text(60), aspect: shape(), platform: rules.text(20) });

/** A clip as the inspector edits it: seconds, percent and words, as text in the inputs. */
export const clipSchema = y.object({
  label: rules.text(120), text: rules.text(500),
  start: seconds('The start', 600), duration: seconds('The length', 600).min(0.1, 'A clip lasts at least 0.1 seconds'), trim: seconds('The trim', 600),
  volume: y.number().typeError('Enter a volume from 0 to 100').min(0, 'From 0 to 100').max(100, 'From 0 to 100').required('Enter a volume'),
  x: y.number().typeError('Enter 0 to 100').min(0, 'From 0 to 100').max(100, 'From 0 to 100').required('Enter 0 to 100'),
  y: y.number().typeError('Enter 0 to 100').min(0, 'From 0 to 100').max(100, 'From 0 to 100').required('Enter 0 to 100'),
  size: y.number().typeError('Enter a size from 12 to 200').min(12, 'From 12 to 200').max(200, 'From 12 to 200').required('Enter a size'),
  color: y.string().matches(/^#[0-9a-f]{6}$/i, 'Pick a colour, like #ffffff').required('Pick a colour'),
});

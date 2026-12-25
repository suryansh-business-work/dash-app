import { desktopCapturer, nativeImage, screen, type NativeImage } from 'electron';
import type { Corner, Settings } from '../../shared/api.ts';
import type { Machine, Picture } from '../machine.ts';
import { reasonOf, type Log } from '../store/log.ts';
import { placeInCorner, type Bitmap } from './overlay.ts';

const MAX_BYTES = 10_000_000;
/** One pixel of a blurred picture stands for this many: no text can be read, the layout can be guessed. */
const BLUR = 24;
/** The longer side of the small picture. */
const THUMB = 320;
/** The photo's share of the picture's width. */
const PHOTO = 0.18;

type Shots = Settings['screenshots'];

/** Takes a picture of every screen that is on. `photo` opens the camera for one frame and gives a data address. */
export const pictureTaker = (photo: () => Promise<string | null>, log: Log): Machine['pictures'] => async (settings, corner) => {
  try {
    const screens = await capture(settings.maxWidth);
    const face = corner && screens.length > 0 ? await photo() : null;
    return screens.map((image, index) => finish(image, settings, index === 0 ? corner : null, face));
  } catch (error) {
    log('picture.failed', { reason: reasonOf(error) });
    return [];
  }
};

/** The pictures of all screens, the main one first. */
async function capture(maxWidth: number): Promise<NativeImage[]> {
  const pixels = screen.getAllDisplays().map(({ size, scaleFactor }) => ({ width: size.width * scaleFactor, height: size.height * scaleFactor }));
  const thumbnailSize = {
    width: Math.round(Math.min(maxWidth, Math.max(...pixels.map(({ width }) => width)))), height: Math.round(Math.max(...pixels.map(({ height }) => height))),
  };
  const main = String(screen.getPrimaryDisplay().id);
  const sources = await desktopCapturer.getSources({ types: ['screen'], thumbnailSize });
  return sources.toSorted((a, b) => Number(b.display_id === main) - Number(a.display_id === main)).map(({ thumbnail }) => thumbnail).filter((image) => !image.isEmpty());
}

function finish(image: NativeImage, { maxWidth, blur, quality }: Shots, corner: Corner | null, face: string | null): Picture {
  let picture = image.getSize().width > maxWidth ? image.resize({ width: maxWidth }) : image;
  // First the blur, then the photo: whoever wants to see the person does not want to see a blurred one.
  if (blur) picture = blurred(picture);
  const webcam = Boolean(corner && face);
  if (corner && face) picture = withPhoto(picture, nativeImage.createFromDataURL(face), corner);
  const jpeg = picture.toJPEG(quality);
  const { width, height } = picture.getSize();
  const thumb = picture.resize(width >= height ? { width: THUMB } : { height: THUMB }).toJPEG(60);
  return { width, height, webcam, thumb, bytes: jpeg.length > MAX_BYTES ? picture.toJPEG(50) : jpeg };
}

/** Made small first and written out, so that nothing of the sharp picture is left to be won back. */
function blurred(image: NativeImage): NativeImage {
  const { width, height } = image.getSize();
  const tiny = image.resize({ width: Math.max(1, Math.round(width / BLUR)), height: Math.max(1, Math.round(height / BLUR)) });
  return nativeImage.createFromBuffer(tiny.toPNG()).resize({ width, height, quality: 'good' });
}

function withPhoto(picture: NativeImage, photo: NativeImage, corner: Corner): NativeImage {
  const small = photo.resize({ width: Math.round(picture.getSize().width * PHOTO) });
  const { data, width, height } = placeInCorner(bitmap(picture), bitmap(small), corner);
  return nativeImage.createFromBitmap(data, { width, height });
}

const bitmap = (image: NativeImage): Bitmap => ({ data: image.toBitmap(), ...image.getSize() });

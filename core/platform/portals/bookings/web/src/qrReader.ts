/** Reads QR codes from the camera in browsers that cannot do it themselves (iPhone, Firefox). A part of its own: only such a browser loads it. */
import decodeQR from 'qr/decode.js';

/** The longer side of the picture it looks at: enough for a ticket, and quick on an old phone. */
const SIDE = 640;

/** Works as the browser's own `BarcodeDetector`: an empty list when there is no code in sight. */
export class QrReader {
  private readonly canvas = document.createElement('canvas');

  detect(video: HTMLVideoElement): Promise<Array<{ rawValue: string }>> {
    const { videoWidth: w, videoHeight: h } = video;
    if (w === 0 || h === 0) return Promise.resolve([]);
    const scale = Math.min(1, SIDE / Math.max(w, h));
    const width = Math.round(w * scale);
    const height = Math.round(h * scale);
    Object.assign(this.canvas, { width, height });
    const picture = this.canvas.getContext('2d', { willReadFrequently: true })!;
    picture.drawImage(video, 0, 0, width, height);
    try {
      return Promise.resolve([{ rawValue: decodeQR({ width, height, data: picture.getImageData(0, 0, width, height).data }) }]);
    } catch {
      return Promise.resolve([]);
    }
  }
}

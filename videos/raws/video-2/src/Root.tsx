import {Composition} from 'remotion';
import {Video2} from './Video2';

export const Root = () => <Composition id="Video2" component={Video2} width={1920} height={1080} fps={30} durationInFrames={148 * 30} />;

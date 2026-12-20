import { downloadPng, errorMessage, notifyError, TrendChart } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import { useTheme } from '@mui/material/styles';
import Typography from '@mui/material/Typography';
import { type ComponentProps, type ReactNode, useRef } from 'react';

type Props = Readonly<{
  name: string;
  /** The part that is saved, when the rest only scrolls it: 'table'. Without it, everything. */
  part?: string;
  /** Written above it, on the page and in the image: an image that is passed on says what it is of. */
  about?: string;
  children: ReactNode;
}>;

/** Something drawn on a page, with a button under it that saves it as an image. A dashboard's frames have their own. */
export function WithImage({ name, part, about, children }: Props) {
  const drawn = useRef<HTMLDivElement>(null);
  const background = useTheme().palette.background.default;
  const save = async () => {
    try {
      const all = drawn.current!;
      await downloadPng(part ? all.querySelector<HTMLElement>(part)! : all, name, background);
    } catch (error) {
      notifyError(`Could not make the image: ${errorMessage(error)}`);
    }
  };
  return (
    <Box sx={{ minWidth: 0 }}>
      <Box ref={drawn}>
        {about && <Typography variant="caption" component="p" color="text.secondary" sx={{ mb: 0.5, overflowWrap: 'anywhere' }}>{about}</Typography>}
        {children}
      </Box>
      <Box sx={{ display: 'flex', justifyContent: 'flex-end' }}>
        <Button size="small" color="inherit" sx={{ minHeight: 44 }} aria-label={`Save as an image: ${name}`} onClick={() => void save()}>Save as an image</Button>
      </Box>
    </Box>
  );
}

/** A chart of a page that is not a dashboard, with its image. */
export function PageChart(props: ComponentProps<typeof TrendChart>) {
  return <WithImage name={props.title}><TrendChart {...props} /></WithImage>;
}

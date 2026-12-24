import { Box } from '@mui/material';
import {
  siApple,
  siAppstore,
  siBitbucket,
  siBrevo,
  siBunnydotnet,
  siClaude,
  siCloudflare,
  siCloudinary,
  siDeepgram,
  siDeepseek,
  siDigitalocean,
  siDiscord,
  siElevenlabs,
  siExpo,
  siFacebook,
  siGithub,
  siGitlab,
  siGmail,
  siGodaddy,
  siGoogle,
  siGoogleanalytics,
  siGooglecalendar,
  siGoogledrive,
  siGooglegemini,
  siGooglemaps,
  siGoogleplay,
  siHere,
  siHostinger,
  siInstagram,
  siLeaflet,
  siMailgun,
  siMapbox,
  siMaptiler,
  siMistralai,
  siMixpanel,
  siOpenrouter,
  siPerplexity,
  siPexels,
  siPixabay,
  siPlausibleanalytics,
  siPosthog,
  siResend,
  siTelegram,
  siThreads,
  siTomtom,
  siUnsplash,
  siVonage,
  siWhatsapp,
  siX,
  siYoutube,
  type SimpleIcon,
} from 'simple-icons';
import type { Provider } from './types.ts';

// Imported one by one so the bundle carries only these paths (bundled, because the page allows no outside scripts).
const ICONS: Record<string, SimpleIcon> = {
  apple: siApple,
  appstore: siAppstore,
  bitbucket: siBitbucket,
  brevo: siBrevo,
  bunnydotnet: siBunnydotnet,
  claude: siClaude,
  cloudflare: siCloudflare,
  cloudinary: siCloudinary,
  deepgram: siDeepgram,
  deepseek: siDeepseek,
  digitalocean: siDigitalocean,
  discord: siDiscord,
  elevenlabs: siElevenlabs,
  expo: siExpo,
  facebook: siFacebook,
  github: siGithub,
  gitlab: siGitlab,
  gmail: siGmail,
  godaddy: siGodaddy,
  google: siGoogle,
  googleanalytics: siGoogleanalytics,
  googlecalendar: siGooglecalendar,
  googledrive: siGoogledrive,
  googlegemini: siGooglegemini,
  googlemaps: siGooglemaps,
  googleplay: siGoogleplay,
  here: siHere,
  hostinger: siHostinger,
  instagram: siInstagram,
  leaflet: siLeaflet,
  mailgun: siMailgun,
  mapbox: siMapbox,
  maptiler: siMaptiler,
  mistralai: siMistralai,
  mixpanel: siMixpanel,
  openrouter: siOpenrouter,
  perplexity: siPerplexity,
  pexels: siPexels,
  pixabay: siPixabay,
  plausibleanalytics: siPlausibleanalytics,
  posthog: siPosthog,
  resend: siResend,
  telegram: siTelegram,
  threads: siThreads,
  tomtom: siTomtom,
  unsplash: siUnsplash,
  vonage: siVonage,
  whatsapp: siWhatsapp,
  x: siX,
  youtube: siYoutube,
};

function initials(name: string): string {
  return name
    .split(/[\s/]+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((word) => word.charAt(0).toUpperCase())
    .join('');
}

/** White on the brand's dark colours, black on its light ones: whichever is easier to read. */
function textOn(colour: string): string {
  const [r, g, b] = [1, 3, 5].map((i) => (parseInt(colour.slice(i, i + 2), 16) / 255) ** 2.2) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.179 ? '#000000' : '#ffffff';
}

/** The provider's brand mark, or its monogram on its brand colour. */
export function ProviderIcon({ provider, size = 28 }: Readonly<{ provider: Provider; size?: number }>) {
  const icon = provider.icon ? ICONS[provider.icon] : undefined;
  const text = provider.monogram ?? initials(provider.name);
  return (
    <Box
      aria-hidden
      sx={{
        width: size,
        height: size,
        flexShrink: 0,
        borderRadius: 1,
        display: 'grid',
        placeItems: 'center',
        bgcolor: icon ? 'transparent' : provider.color,
        border: icon ? '1px solid' : 'none',
        borderColor: 'divider',
        color: textOn(provider.color),
        fontSize: size * (text.length > 2 ? 0.28 : 0.38),
        fontWeight: 700,
        letterSpacing: '-0.02em',
      }}
    >
      {icon ? (
        <svg viewBox="0 0 24 24" width={size * 0.62} height={size * 0.62} fill={`#${icon.hex}`} role="presentation">
          <path d={icon.path} />
        </svg>
      ) : (
        text
      )}
    </Box>
  );
}

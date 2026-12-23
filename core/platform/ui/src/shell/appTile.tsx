import AccountBalanceRounded from '@mui/icons-material/AccountBalanceRounded';
import AccountTreeRounded from '@mui/icons-material/AccountTreeRounded';
import ApartmentRounded from '@mui/icons-material/ApartmentRounded';
import AutoAwesomeRounded from '@mui/icons-material/AutoAwesomeRounded';
import BadgeRounded from '@mui/icons-material/BadgeRounded';
import BarChartRounded from '@mui/icons-material/BarChartRounded';
import CampaignRounded from '@mui/icons-material/CampaignRounded';
import ChatBubbleRounded from '@mui/icons-material/ChatBubbleRounded';
import CloudUploadRounded from '@mui/icons-material/CloudUploadRounded';
import CodeRounded from '@mui/icons-material/CodeRounded';
import DescriptionRounded from '@mui/icons-material/DescriptionRounded';
import EventAvailableRounded from '@mui/icons-material/EventAvailableRounded';
import FactCheckRounded from '@mui/icons-material/FactCheckRounded';
import GavelRounded from '@mui/icons-material/GavelRounded';
import GroupsRounded from '@mui/icons-material/GroupsRounded';
import HandshakeRounded from '@mui/icons-material/HandshakeRounded';
import HeadsetMicRounded from '@mui/icons-material/HeadsetMicRounded';
import HubRounded from '@mui/icons-material/HubRounded';
import InsightsRounded from '@mui/icons-material/InsightsRounded';
import LinkRounded from '@mui/icons-material/LinkRounded';
import LocalLaundryServiceRounded from '@mui/icons-material/LocalLaundryServiceRounded';
import PersonRounded from '@mui/icons-material/PersonRounded';
import PointOfSaleRounded from '@mui/icons-material/PointOfSaleRounded';
import ShieldRounded from '@mui/icons-material/ShieldRounded';
import SmartToyRounded from '@mui/icons-material/SmartToyRounded';
import StorefrontRounded from '@mui/icons-material/StorefrontRounded';
import TimerRounded from '@mui/icons-material/TimerRounded';
import TranslateRounded from '@mui/icons-material/TranslateRounded';
import ViewInArRounded from '@mui/icons-material/ViewInArRounded';
import WebRounded from '@mui/icons-material/WebRounded';
import WidgetsRounded from '@mui/icons-material/WidgetsRounded';
import type { SvgIconComponent } from '@mui/icons-material';
import Box from '@mui/material/Box';

/** The launcher's picture of each portal, by its id; a portal not listed here gets a generic one. */
const PICTURES = new Map<string, SvgIconComponent>([
  ['admin', ShieldRounded], ['analytics', BarChartRounded], ['logs', DescriptionRounded], ['ai', AutoAwesomeRounded],
  ['integrations', LinkRounded], ['uploads', CloudUploadRounded], ['workflows', AccountTreeRounded], ['intel', InsightsRounded],
  ['crm', GroupsRounded], ['marketing', CampaignRounded], ['website', WebRounded], ['communications', ChatBubbleRounded],
  ['ecomm', StorefrontRounded], ['agents', SmartToyRounded], ['bookings', EventAvailableRounded],
  ['finance', AccountBalanceRounded], ['legal', GavelRounded], ['support', HeadsetMicRounded], ['client', HandshakeRounded],
  ['realstate', ApartmentRounded], ['laundry', LocalLaundryServiceRounded], ['pos', PointOfSaleRounded],
  ['tech', ViewInArRounded], ['developers', CodeRounded], ['localization', TranslateRounded], ['mcp', HubRounded],
  ['tests', FactCheckRounded], ['hr', BadgeRounded], ['employee', PersonRounded], ['tracker', TimerRounded],
]);

/** One hue per group, so the portals of a group read as a family; other groups share a neutral blue. */
const HUES: Record<string, number> = { workspace: 222, growth: 340, operations: 160, product: 265, people: 28 };

export function hueOf(group: string): number {
  return HUES[group] ?? 210;
}

/** A portal's icon on a tinted square of its group's colour; `size` is the square's side in pixels. */
export function AppTile({ id, group, size = 40 }: Readonly<{ id: string; group: string; size?: number }>) {
  const Picture = PICTURES.get(id) ?? WidgetsRounded;
  const hue = hueOf(group);
  return (
    <Box
      aria-hidden
      sx={(theme) => {
        const dark = theme.palette.mode === 'dark';
        return {
          width: size, height: size, flexShrink: 0, borderRadius: '12px', display: 'grid', placeItems: 'center',
          color: `hsl(${hue} 70% ${dark ? 72 : 40}%)`, bgcolor: `hsl(${hue} 80% ${dark ? 60 : 50}% / ${dark ? 0.18 : 0.12})`,
        };
      }}
    >
      <Picture sx={{ fontSize: Math.round(size * 0.6) }} />
    </Box>
  );
}

import AccountTree from '@mui/icons-material/AccountTreeOutlined';
import Apartment from '@mui/icons-material/ApartmentOutlined';
import LocalLaundryService from '@mui/icons-material/LocalLaundryServiceOutlined';
import PointOfSale from '@mui/icons-material/PointOfSaleOutlined';
import PhoneIphone from '@mui/icons-material/PhoneIphoneOutlined';
import AdminPanelSettings from '@mui/icons-material/AdminPanelSettingsOutlined';
import AccountBalance from '@mui/icons-material/AccountBalanceOutlined';
import AutoAwesome from '@mui/icons-material/AutoAwesomeOutlined';
import Badge from '@mui/icons-material/BadgeOutlined';
import BarChart from '@mui/icons-material/BarChartOutlined';
import Campaign from '@mui/icons-material/CampaignOutlined';
import ChatBubble from '@mui/icons-material/ChatBubbleOutlineOutlined';
import CloudUpload from '@mui/icons-material/CloudUploadOutlined';
import Code from '@mui/icons-material/CodeOutlined';
import ContentCut from '@mui/icons-material/ContentCutOutlined';
import Description from '@mui/icons-material/DescriptionOutlined';
import EventAvailable from '@mui/icons-material/EventAvailableOutlined';
import FactCheck from '@mui/icons-material/FactCheckOutlined';
import Gavel from '@mui/icons-material/GavelOutlined';
import Groups from '@mui/icons-material/GroupsOutlined';
import HeadsetMic from '@mui/icons-material/HeadsetMicOutlined';
import Handshake from '@mui/icons-material/HandshakeOutlined';
import Hub from '@mui/icons-material/HubOutlined';
import Insights from '@mui/icons-material/InsightsOutlined';
import Inventory2 from '@mui/icons-material/Inventory2Outlined';
import Link from '@mui/icons-material/LinkOutlined';
import Person from '@mui/icons-material/PersonOutlineOutlined';
import Loyalty from '@mui/icons-material/LoyaltyOutlined';
import Restaurant from '@mui/icons-material/RestaurantOutlined';
import Shield from '@mui/icons-material/ShieldOutlined';
import SmartToy from '@mui/icons-material/SmartToyOutlined';
import Storefront from '@mui/icons-material/StorefrontOutlined';
import Timer from '@mui/icons-material/TimerOutlined';
import Translate from '@mui/icons-material/TranslateOutlined';
import TwoWheeler from '@mui/icons-material/TwoWheelerOutlined';
import ViewInAr from '@mui/icons-material/ViewInArOutlined';
import Web from '@mui/icons-material/WebOutlined';
import Widgets from '@mui/icons-material/WidgetsOutlined';
import type { SvgIconComponent } from '@mui/icons-material';
import { alpha, Box } from '@mui/material';

/** The catalog names an icon key per app; unknown keys get a generic icon. */
const ICONS: Record<string, SvgIconComponent> = {
  superadmin: AdminPanelSettings, admin: Shield, analytics: BarChart, logs: Description, ai: AutoAwesome, integrations: Link,
  crm: Groups, marketing: Campaign, website: Web, communications: ChatBubble, finance: AccountBalance, legal: Gavel,
  support: HeadsetMic, tech: ViewInAr, developers: Code, hr: Badge, employee: Person, client: Handshake,
  ecomm: Storefront, uploads: CloudUpload, workflows: AccountTree, agents: SmartToy, intel: Insights,
  localization: Translate, mcp: Hub, tests: FactCheck, tracker: Timer, bookings: EventAvailable, realstate: Apartment, laundry: LocalLaundryService, pos: PointOfSale,
  salon: ContentCut, customers: Loyalty, dine: Restaurant, fleet: TwoWheeler, inventory: Inventory2, mobile: PhoneIphone,
};

export function appIconFor(icon: string): SvgIconComponent {
  return ICONS[icon] ?? Widgets;
}

/** An app's icon on a soft primary tile; `size` is the tile's side in pixels. */
export function AppIcon({ icon, size = 32 }: Readonly<{ icon: string; size?: number }>) {
  const Icon = appIconFor(icon);
  return (
    <Box aria-hidden sx={{ width: size, height: size, flexShrink: 0, borderRadius: size >= 40 ? 2 : 1, display: 'grid', placeItems: 'center',
      bgcolor: (t) => alpha(t.palette.primary.main, t.palette.mode === 'dark' ? 0.2 : 0.1), color: 'primary.main' }}>
      <Icon sx={{ fontSize: Math.round(size * 0.58) }} />
    </Box>
  );
}

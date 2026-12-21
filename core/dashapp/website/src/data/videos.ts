// The films on the home page. Files are in public/media: the picture has no burned-in captions, the player shows the
// WebVTT track and offers the SRT as a download. Made in videos/ at the repository root.
export type Video = { id: string; tab: string; title: string; summary: string; length: string; file: string };

export const VIDEOS: Video[] = [
  {
    id: 'story',
    tab: 'Asha’s bakery',
    title: 'From an idea to a running business',
    summary: 'One client story: the idea, the signed plan, the thirty days, then running the business.',
    length: '1:21',
    file: 'dashapp-video-3',
  },
  {
    id: 'evidence',
    tab: 'Trust the evidence',
    title: 'Don’t trust the demo. Trust the evidence.',
    summary: 'Why a good demo is not proof, and how DashApp checks a product with AI agents and people.',
    length: '1:30',
    file: 'dashapp-video-1',
  },
  {
    id: 'portals',
    tab: '27 portals + your AI',
    title: 'Every portal, and how your AI connects to it',
    summary: 'CRM, Marketing, Finance, HR and the rest, then connecting Claude or ChatGPT over MCP, step by step.',
    length: '2:28',
    file: 'dashapp-video-2',
  },
];

/** The MCP portal's own pages, by section id (`../../portal.json`). */
import type { CustomSections } from '@dashapp/platform-ui';
import { Calls } from './Calls.tsx';
import { Connect } from './Connect.tsx';
import { Connections } from './Connections.tsx';
import { Coverage } from './Coverage.tsx';
import { Overview } from './Overview.tsx';
import { Prompts } from './Prompts.tsx';
import { Settings } from './Settings.tsx';
import { Shared } from './Shared.tsx';
import { Tokens } from './Tokens.tsx';
import { Tools } from './Tools.tsx';

export const custom: CustomSections = { overview: Overview, connect: Connect, connections: Connections, tokens: Tokens, shared: Shared, ready: Prompts, tools: Tools, coverage: Coverage, calls: Calls, settings: Settings };

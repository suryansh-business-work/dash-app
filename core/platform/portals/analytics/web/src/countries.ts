/** Where a country lies, roughly its middle: ISO code, latitude, longitude. Enough to put a dot on a map, never to find a place. */
const CENTRES =
  'AF:33,65;AL:41,20;DZ:28,3;AO:-12,18;AR:-34,-64;AM:40,45;AU:-25,134;AT:47,14;AZ:40,48;BD:24,90;BY:53,28;BE:51,4;BJ:9,2;BO:-17,-65;BA:44,18;BW:-22,24;BR:-10,-52;BG:43,25;BF:12,-2;BI:-3,30;KH:13,105;CM:6,12;CA:56,-106;CF:7,21;TD:15,19;CL:-30,-71;CN:35,104;CO:4,-72;CG:-1,15;CD:-3,23;CR:10,-84;CI:7,-5;HR:45,16;CU:22,-79;CY:35,33;CZ:49,15;DK:56,10;DO:19,-70;EC:-1,-78;EG:27,30;SV:14,-89;ER:15,39;EE:59,26;ET:9,40;FI:64,26;FR:46,2;GA:-1,12;GM:13,-15;GE:42,43;DE:51,10;GH:8,-1;GR:39,22;GT:15,-90;GN:10,-11;HT:19,-72;HN:15,-87;HK:22,114;HU:47,20;IS:65,-18;IN:21,78;ID:-2,118;IR:32,53;IQ:33,44;IE:53,-8;IL:31,35;IT:42,12;JM:18,-77;JP:36,138;JO:31,36;KZ:48,67;KE:0,38;KW:29,48;KG:41,75;LA:19,103;LV:57,25;LB:34,36;LR:6,-9;LY:27,17;LT:55,24;LU:50,6;MG:-19,47;MW:-13,34;MY:4,102;ML:17,-4;MR:20,-10;MU:-20,57;MX:23,-102;MD:47,29;MN:46,105;ME:42,19;MA:32,-6;MZ:-18,35;MM:21,96;NA:-22,17;NP:28,84;NL:52,5;NZ:-41,174;NI:13,-85;NE:17,8;NG:10,8;KP:40,127;MK:41,22;NO:62,10;OM:21,56;PK:30,70;PA:9,-80;PG:-6,144;PY:-23,-58;PE:-10,-76;PH:13,122;PL:52,19;PT:39,-8;PR:18,-66;QA:25,51;RO:46,25;RU:60,100;RW:-2,30;SA:24,45;SN:14,-14;RS:44,21;SL:8,-11;SG:1,104;SK:49,19;SI:46,15;SO:6,46;ZA:-29,24;KR:36,128;SS:7,30;ES:40,-4;LK:7,81;SD:15,30;SR:4,-56;SE:62,15;CH:47,8;SY:35,38;TW:24,121;TJ:39,71;TZ:-6,35;TH:15,101;TG:8,1;TT:11,-61;TN:34,9;TR:39,35;TM:39,59;UG:1,32;UA:49,32;AE:24,54;GB:54,-2;US:39,-98;UY:-33,-56;UZ:41,64;VE:7,-66;VN:16,108;YE:15,48;ZM:-14,28;ZW:-19,30;PS:32,35;XK:42,21;BH:26,50;BN:4,114;BT:27,90;MV:3,73;MT:36,14;AD:42,2;MC:44,7;LI:47,9;SM:44,12;IM:54,-4;GL:72,-40;FJ:-18,178;NC:-21,165;PF:-17,-149;GU:13,145;BS:25,-77;BB:13,-59;GY:5,-59;BZ:17,-88;TL:-9,126;DJ:12,43;LS:-29,28;SZ:-26,31;GQ:2,10;CV:16,-24;KM:-12,44;SC:-5,55;ST:1,7;MO:22,114;AW:12,-70;CW:12,-69;KY:19,-81;BM:32,-65;JE:49,-2;GG:50,-2';

const BY_CODE = new Map<string, [number, number]>(
  CENTRES.split(';').map((one) => {
    const [code, place] = one.split(':') as [string, string];
    const [lat, lon] = place.split(',').map(Number) as [number, number];
    return [code, [lat, lon]];
  }),
);

/** The latitude and longitude of the middle of a country, by its two-letter code in any case; null when it is not known. */
export const centreOf = (code: string): [number, number] | null => BY_CODE.get(code.trim().toUpperCase()) ?? null;

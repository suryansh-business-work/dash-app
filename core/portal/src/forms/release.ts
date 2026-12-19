/** Yup check of an app's release settings: the same rules and words as releaseConfigSchema in server/integrationSchemas.ts. */
import { object, string } from 'yup';
import { text, tooLong, tooShort } from './check.ts';

const appId = string().defined().trim().matches(/^[a-zA-Z][a-zA-Z0-9]*(\.[a-zA-Z][a-zA-Z0-9_]*)+$/, 'Use reverse-domain form, for example com.example.petcare');

export const releaseForm = object({
  iosBundleId: appId,
  androidPackage: appId,
  githubRepo: string().defined().trim().matches(/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/, 'Enter owner/repository'),
  branch: text(100, tooLong(100)).min(1, tooShort(1)).matches(/^[\w./-]+$/, 'Enter a branch name'),
  slackChannelId: string().defined().trim().matches(/^([CG][A-Z0-9]{8,})?$/, 'Enter a channel ID such as C0123456789, or leave it blank to use the default'),
});

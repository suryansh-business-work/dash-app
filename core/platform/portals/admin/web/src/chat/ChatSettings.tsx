/** How chat works for one person: what Enter does, how large the words are, and whether it makes a sound. */
import { FormDialog, FormSelect, FormSwitch, notifySuccess, request, t, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import { type ChatSettings, chatApi, type Overview } from './api.ts';

const schema = y.object({
  enterSends: y.boolean().default(false),
  textSize: y.string().oneOf(['small', 'normal', 'large']).required(),
  sounds: y.boolean().default(true),
});

/** How large the words of a message are. */
export const SIZES: Record<ChatSettings['textSize'], string | undefined> = { small: '0.8125rem', normal: undefined, large: '1.125rem' };

export function SettingsDialog({ settings, onSaved, onClose }: Readonly<{ settings: Overview['settings']; onSaved: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(schema, {
    defaultValues: settings,
    onSubmit: async (v) => {
      await request(chatApi(org.slug, '/settings'), { method: 'PUT', body: v });
      notifySuccess(t('Chat settings saved.'));
      onSaved();
      onClose();
    },
  });
  return (
    <FormDialog title={t('Chat settings')} submitLabel={t('Save')} form={form} onClose={onClose}>
      <FormSwitch name="enterSends" label={t('Enter sends the message')} hint={t('Shift and Enter make a new line then.')} />
      <FormSelect name="textSize" label={t('Size of the words')} options={[{ value: 'small', label: t('Small') }, { value: 'normal', label: t('Normal') }, { value: 'large', label: t('Large') }]} />
      <FormSwitch name="sounds" label={t('Sounds')} hint={t('For a new message and for a call that rings.')} />
    </FormDialog>
  );
}

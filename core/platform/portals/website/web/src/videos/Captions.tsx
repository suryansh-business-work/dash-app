/**
 * Captions of the website's videos: written from what is said in a video file by the speech service in Integrations,
 * changed line by line, read from a .vtt or .srt file and downloaded as .vtt. The site's players show the ready ones.
 */
import { Form, FormNumber, FormRows, FormSelect, FormSubmit, FormText, notifyError, notifySuccess, request, SectionHeader, StatusChip, useApi, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState, type ChangeEvent } from 'react';
import { captionsPath, post, put, siteApi, txt, type Caption, type Cue, type VideoCaptions } from '../api.ts';
import { Loaded, Nothing, useAct, useParam, useRecords, useSite } from '../common.tsx';
import { captionsSchema, makeCaptionsSchema } from '../schemas.ts';
import { asMs, asSeconds, readCaptions, toVtt } from './captionFiles.ts';

type Row = { start: number | string; end: number | string; text: string };

export function Captions({ title }: Readonly<{ title: string }>) {
  const [video, setVideo] = useParam('video');
  const videos = useRecords(video ? null : 'videos');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Words on the website's videos, for people who watch without sound or cannot hear. Visitors see the ready ones in the player." />
      {video ? <OneVideo id={video} onBack={() => setVideo(null)} /> : (
        <Loaded state={videos}>
          {(list) => (list.length === 0 ? <Nothing>Add a video under Videos first.</Nothing> : (
            <Stack spacing={1}>
              {list.map((r) => (
                <Paper key={r.id} variant="outlined" sx={{ p: 1.5, display: 'flex', alignItems: 'center', gap: 1 }}>
                  <Box sx={{ flexGrow: 1, minWidth: 0 }}>
                    <Typography variant="subtitle2">{txt(r, 'title')}</Typography>
                    <Typography variant="body2" color="text.secondary" noWrap>{txt(r, 'url')}</Typography>
                  </Box>
                  <Button variant="outlined" onClick={() => setVideo(r.id)} aria-label={`Captions of ${txt(r, 'title')}`}>Captions</Button>
                </Paper>
              ))}
            </Stack>
          ))}
        </Loaded>
      )}
    </Stack>
  );
}

function OneVideo({ id, onBack }: Readonly<{ id: string; onBack: () => void }>) {
  const { org } = useSite();
  const state = useApi<VideoCaptions>(siteApi(org, captionsPath(id)));
  return (
    <Stack spacing={2}>
      <Box><Button color="inherit" onClick={onBack}>All videos</Button></Box>
      <Loaded state={state}>{(data) => <Panel data={data} reload={state.reload} />}</Loaded>
    </Stack>
  );
}

function Panel({ data, reload }: Readonly<{ data: VideoCaptions; reload: () => void }>) {
  const { video, captions } = data;
  const [chosen, setChosen] = useState(captions[0]?.language ?? '');
  const shown = captions.find((c) => c.language === chosen) ?? captions[0];
  return (
    <Stack spacing={2}>
      <Typography variant="h6">{video.title}</Typography>
      {video.file ? (
        <>
          <Make data={data} onMade={(language) => { setChosen(language); reload(); }} />
          {shown ? (
            <>
              <Tabs value={shown.language} onChange={(_, v: string) => setChosen(v)} aria-label="Languages">
                {captions.map((c) => <Tab key={c.language} value={c.language} label={c.label} />)}
              </Tabs>
              <Editor key={`${shown.language}-${shown.at}`} caption={shown} data={data} onChanged={reload} />
            </>
          ) : <Nothing>No captions yet. Write them from the video above.</Nothing>}
        </>
      ) : (
        <Alert severity="info">YouTube and Vimeo make captions of their own: turn them on there. Captions here are for video files (MP4 or WebM).</Alert>
      )}
    </Stack>
  );
}

function Make({ data, onMade }: Readonly<{ data: VideoCaptions; onMade: (language: string) => void }>) {
  const { org } = useSite();
  const known = new Set(data.languages.map((l) => l.value));
  const options = [...data.languages, ...data.captions.filter((c) => !known.has(c.language)).map((c) => ({ value: c.language, label: c.label }))];
  const form = useSchemaForm(makeCaptionsSchema, {
    defaultValues: { language: data.captions[0]?.language ?? 'en' },
    onSubmit: async ({ language }) => {
      const made = await post<Caption>(org, captionsPath(data.video.id), { language });
      if (made.status === 'failed') notifyError(made.error);
      else notifySuccess('Captions written.');
      onMade(language);
    },
  });
  return (
    <Paper variant="outlined" sx={{ p: 2 }}>
      <Form form={form} label="Write captions">
        <Typography variant="subtitle2">Write captions from the video</Typography>
        <Typography variant="body2" color="text.secondary">
          The speech service in Integrations listens to the video in the language you choose. It can take a few minutes, and it replaces the captions in that language.
        </Typography>
        <FormSelect name="language" label="Language spoken" options={options} />
        <FormSubmit sx={{ alignSelf: 'flex-start' }} busyLabel="Listening…">Write captions</FormSubmit>
      </Form>
    </Paper>
  );
}

const STATUS = { ready: ['Ready', 'good'], failed: ['Failed', 'bad'], pending: ['Being written', 'info'] } as const;

/** Shows the lines on the preview player while they are edited. */
function usePreview(cues: readonly Cue[]) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const player = ref.current!;
    // Browsers give a track; a page drawn without a media engine gives none.
    const track = player.addTextTrack('subtitles', 'Preview') as TextTrack | undefined;
    if (!track) return;
    for (const c of cues) track.addCue(new VTTCue(c.start / 1000, c.end / 1000, c.text));
    track.mode = 'showing';
  }, [cues]);
  return ref;
}

function Editor({ caption, data, onChanged }: Readonly<{ caption: Caption; data: VideoCaptions; onChanged: () => void }>) {
  const { org } = useSite();
  const act = useAct();
  const path = captionsPath(data.video.id, caption.language);
  const preview = usePreview(caption.cues);
  const form = useSchemaForm(captionsSchema, {
    defaultValues: { cues: caption.cues.map<Row>((c) => ({ start: asSeconds(c.start), end: asSeconds(c.end), text: c.text })) },
    onSubmit: async ({ cues }) => {
      await put(org, path, { cues: cues.map((c) => ({ start: asMs(c.start), end: asMs(c.end), text: c.text })) });
      notifySuccess('Captions saved.');
      onChanged();
    },
  });
  const [label, tone] = STATUS[caption.status];
  const read = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    event.target.value = '';
    if (!file) return;
    const cues = readCaptions(await file.text());
    if (cues.length === 0) {
      notifyError('No captions were found in this file.');
      return;
    }
    form.setValue('cues', cues.map((c) => ({ start: asSeconds(c.start), end: asSeconds(c.end), text: c.text })), { shouldDirty: true });
    notifySuccess(`${cues.length} lines read. Save to keep them.`);
  };
  const remove = async () => {
    const ask = { title: `Delete the ${caption.label} captions?`, message: 'Visitors no longer see them.', confirmLabel: 'Delete', destructive: true };
    if (await act(() => request(siteApi(org, path), { method: 'DELETE' }), { ask, done: 'Captions deleted.' })) onChanged();
  };
  const lastEnd = () => {
    const rows = form.getValues('cues') as Row[];
    return Number(rows.at(-1)?.end ?? 0);
  };
  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
        <StatusChip label={label} tone={tone} />
        <StatusChip label={caption.source === 'edited' ? 'Changed by a person' : 'Made by the speech service'} />
        <Typography variant="body2" color="text.secondary">{caption.cues.length} lines{caption.by ? `, last by ${caption.by}` : ''}</Typography>
      </Stack>
      {caption.status === 'failed' && <Alert severity="error">{caption.error}</Alert>}
      {caption.status === 'pending' && (
        <Alert severity="info" action={<Button color="inherit" onClick={onChanged}>Reload</Button>}>The speech service is writing these captions.</Alert>
      )}
      <Box component="video" ref={preview} src={data.video.url} controls preload="metadata" aria-label="Preview" sx={{ width: '100%', maxWidth: 560, borderRadius: 1, bgcolor: 'common.black' }} />
      <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
        <Button component="label" variant="outlined">
          Read a .vtt or .srt file
          <input hidden type="file" accept=".vtt,.srt,text/vtt" aria-label="Captions file" onChange={(e) => void read(e)} />
        </Button>
        <Button variant="outlined" href={`data:text/vtt;charset=utf-8,${encodeURIComponent(toVtt(caption.cues))}`} download={`captions-${caption.language}.vtt`}>Download .vtt</Button>
        <Button color="error" onClick={() => void remove()}>Delete</Button>
      </Stack>
      <Form form={form} label="Lines">
        <FormRows<Row> name="cues" label="Line" max={2000} newRow={() => ({ start: lastEnd(), end: lastEnd() + 2, text: '' })} addLabel="Add a line">
          {(nameOf) => (
            <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
              <FormNumber name={nameOf('start')} label="From (seconds)" />
              <FormNumber name={nameOf('end')} label="To (seconds)" />
              <Box sx={{ flexGrow: 1 }}><FormText name={nameOf('text')} label="Words" /></Box>
            </Stack>
          )}
        </FormRows>
        <FormSubmit sx={{ alignSelf: 'flex-start' }}>Save captions</FormSubmit>
      </Form>
    </Stack>
  );
}

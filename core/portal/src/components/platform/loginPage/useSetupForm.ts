import { useEffect, useState } from 'react';
import { useForm, useWatch, type DefaultValues, type FieldValues, type Path } from 'react-hook-form';
import type { AnyObjectSchema } from 'yup';
import { api, ApiError } from '../../../api.ts';
import { checkWith } from '../../../forms/check.ts';
import { fieldErrors } from '../../login/submitError.ts';
import type { ImageChange } from './ImageField.tsx';

export type ImageName = 'image' | 'imageDark' | 'logo';
const IMAGES: readonly ImageName[] = ['image', 'imageDark', 'logo'];

export type SetupMessage = { kind: 'success' | 'error' | 'stale'; text: string };

type Options<S extends FieldValues, V> = {
  /** The API address that reads (GET), saves (PUT) and resets (DELETE) the page. */
  path: string;
  view: V & { settings: S; version: number };
  onView: (view: V & { settings: S; version: number }) => void;
  schema: AnyObjectSchema;
  toForm?: (settings: S) => S;
  saved: (view: V & { settings: S; version: number }) => string;
};

const CHECK_FIELDS: SetupMessage = { kind: 'error', text: 'Nothing was saved. Check the marked fields.' };

/** What both login page forms share: the settings and images in one save, the messages, and warnings about lost work. */
export function useSetupForm<S extends FieldValues, V>({ path, view, onView, schema, toForm = (settings) => settings, saved }: Options<S, V>) {
  type View = V & { settings: S; version: number };
  const form = useForm<S>({ resolver: checkWith<S>(schema), defaultValues: toForm(view.settings) as DefaultValues<S> });
  const values = useWatch({ control: form.control }) as S;
  const [images, setImages] = useState<Partial<Record<ImageName, ImageChange>>>({});
  const [imageErrors, setImageErrors] = useState<Partial<Record<ImageName, string | undefined>>>({});
  const [message, setMessage] = useState<SetupMessage | null>(null);
  const [working, setWorking] = useState(false);
  const { isDirty, isSubmitting } = form.formState;
  const dirty = isDirty || IMAGES.some((name) => images[name] !== undefined);

  // Closing the tab with unsaved changes asks first.
  useEffect(() => {
    if (!dirty) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [dirty]);

  const show = (next: View, done: SetupMessage | null) => {
    onView(next);
    form.reset(toForm(next.settings));
    setImages({});
    setImageErrors({});
    setMessage(done);
  };

  const failed = (error: unknown) => {
    if (!(error instanceof ApiError)) return setMessage({ kind: 'error', text: 'Could not reach the server. Your changes are still here; try again.' });
    const named = fieldErrors(error, [...form.control._names.mount] as Array<Path<S>>, form.setError);
    const marked = Object.fromEntries(IMAGES.map((name) => [name, error.fields[name] ?? error.fields[`${name}.data`]]));
    setImageErrors(marked);
    if (named || IMAGES.some((name) => marked[name])) setMessage(CHECK_FIELDS);
    else setMessage({ kind: error.status === 409 ? 'stale' : 'error', text: error.message });
  };

  const save = form.handleSubmit(async (input) => {
    setMessage(null);
    const files = Object.fromEntries(IMAGES.filter((name) => images[name] !== undefined).map((name) => {
      const change = images[name];
      return [name, change ? { mime: change.mime, data: change.data } : null];
    }));
    try {
      const next = await api<View>(path, { method: 'PUT', body: { ...input, version: view.version, ...files } });
      show(next, { kind: 'success', text: saved(next) });
    } catch (error) {
      failed(error);
    }
  }, () => setMessage(CHECK_FIELDS));

  const run = async (method: 'DELETE' | 'GET', text: string) => {
    setWorking(true);
    try {
      show(await api<View>(path, { method }), { kind: 'success', text });
    } catch (error) {
      failed(error);
    } finally {
      setWorking(false);
    }
  };

  return {
    form, values, images, imageErrors, dirty, message, setMessage, save, busy: isSubmitting || working, saving: isSubmitting, working,
    setImage: (name: ImageName) => (change: ImageChange) => setImages((current) => ({ ...current, [name]: change })),
    reload: () => run('GET', 'Reloaded. These are the latest settings.'), reset: (text: string) => run('DELETE', text), discard: () => show(view, null),
  };
}

export type SetupForm = Pick<ReturnType<typeof useSetupForm>, 'dirty' | 'message' | 'busy' | 'saving' | 'reload' | 'discard'>;

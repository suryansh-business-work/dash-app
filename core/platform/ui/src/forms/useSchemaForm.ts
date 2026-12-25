import { yupResolver } from '@hookform/resolvers/yup';
import { useRef, useState } from 'react';
import { get, useForm, type DefaultValues, type Field, type FieldValues, type Resolver, type UseFormProps, type UseFormReturn } from 'react-hook-form';
import type { AnySchema, InferType } from 'yup';
import { ApiError, errorMessage } from '../api.ts';
import { t } from '../i18n/texts.ts';
import { savedNotice } from '../layout/discard.ts';

export type SubmitIntent = 'save' | 'continue';
/** Messages by field path (`name`, `contacts.0.email`). */
export type FormErrors = Record<string, string>;

/** React Hook Form's form (`watch`, `setValue`, `reset`, `control`, …) and what a screen needs around it. */
export type SchemaForm<V extends FieldValues = any, O = any> = UseFormReturn<V, unknown, O> & {
  /** Checks, then calls `onSubmit` once. Null when it was saved, else the messages by field (none for another failure). */
  submit: (event?: { preventDefault: () => void; stopPropagation: () => void }, intent?: SubmitIntent) => Promise<FormErrors | null>;
  errors: FormErrors;
  /** What went wrong apart from the fields, for one line under the form. */
  problem: string | null;
  /** Being checked or sent. */
  busy: boolean;
  /** The values differ from the ones the form opened with (or was last `reset` to). */
  changed: boolean;
};

/** Any form of `useSchemaForm`, for what draws one (the types of its values do not matter there). */
export type AnyForm = { [K in keyof UseFormReturn]: any } & Pick<SchemaForm, 'submit' | 'errors' | 'problem' | 'busy' | 'changed'>;

/** React Hook Form's nested errors as messages by path. */
export function flatErrors(errors: object, above = ''): FormErrors {
  const out: FormErrors = {};
  for (const [key, node] of Object.entries(errors)) {
    if (!node || typeof node !== 'object') continue;
    const path = [above, key === 'root' ? '' : key].filter(Boolean).join('.');
    if (typeof node.message === 'string') out[path] = t(node.message);
    else Object.assign(out, flatErrors(node, path));
  }
  return out;
}

type Options<V extends FieldValues, O> = Omit<UseFormProps<V, unknown, O>, 'resolver' | 'mode' | 'defaultValues'> & {
  /** Every field, as its input holds it (text for a number). */
  defaultValues: V;
  /**
   * Gets what the schema made of the values: trimmed, numbers as numbers, nothing it does not name. Throw to keep the
   * form open: an `ApiError` puts its `fields` at the fields, any other message shows as one line. Without it the
   * values are only used on the page (`watch`).
   */
  onSubmit?: (values: O, intent: SubmitIntent) => unknown;
};

/**
 * A form checked by a Yup schema: a field when it is left, from then on with every change, and all of them on submit,
 * which then focuses the first wrong one. Give it to `Form`, `FormDialog`, `SectionedForm` or `Wizard`, and put
 * `FormText`, `FormSelect` … with the fields' names inside.
 */
export function useSchemaForm<S extends AnySchema, V extends FieldValues>(schema: S, { onSubmit, defaultValues, ...options }: Options<V, InferType<S>>): SchemaForm<V, InferType<S>> {
  const form = useForm<V, unknown, InferType<S>>({
    mode: 'onTouched',
    shouldFocusError: false,
    ...options,
    defaultValues: defaultValues as DefaultValues<V>,
    resolver: yupResolver(schema as never, { stripUnknown: true }, { mode: 'sync' }) as unknown as Resolver<V, unknown, InferType<S>>,
  });
  const { errors, isDirty, isSubmitting } = form.formState;
  const [problem, setProblem] = useState<string | null>(null);
  const sending = useRef(false);

  const submit: SchemaForm['submit'] = async (event, intent = 'save') => {
    // Now: the event is over, and the form perhaps gone, by the time it is saved.
    const saved = savedNotice((event as { target?: EventTarget } | undefined)?.target);
    event?.preventDefault();
    // A dialog opened from inside another form: its submit must not reach that form.
    event?.stopPropagation();
    if (sending.current) return {};
    sending.current = true;
    setProblem(null);
    let wrong: FormErrors | null = null;
    let failure = '';
    await form.handleSubmit(
      async (values) => {
        try {
          await onSubmit?.(values, intent);
        } catch (error) {
          failure = errorMessage(error);
          wrong = error instanceof ApiError ? error.fields : {};
          for (const [name, message] of Object.entries(wrong)) form.setError(name as never, { type: 'server', message });
        }
      },
      (found) => { wrong = flatErrors(found); },
    )();
    sending.current = false;
    if (!wrong) {
      saved();
      return null;
    }
    const { _fields, _names } = form.control;
    const isAt = (name: string, key: string) => key === name || key.startsWith(`${name}.`);
    const keys = Object.keys(wrong);
    const fieldOf = (name: string) => (get(_fields, name) as Field | undefined)?._f;
    const shown = [..._names.mount].filter((name) => fieldOf(name)?.mount);
    const first = shown.find((name) => keys.some((key) => isAt(name, key)));
    // Now, and not a moment later as setFocus does: what the screen does next with the focus has the last word.
    if (first) fieldOf(first)!.ref.focus?.();
    // A message for a field that is not on the screen would never be read.
    const hidden = keys.filter((key) => ![...shown, ..._names.array].some((name) => isAt(name, key)));
    setProblem([failure, ...hidden.map((key) => wrong![key])].filter(Boolean).join(' ') || null);
    return wrong;
  };

  return { ...form, submit, errors: flatErrors(errors), problem, busy: isSubmitting, changed: isDirty };
}

import { useState, type FormEvent } from 'react';
import { useForm, type DefaultValues, type FieldValues, type Path } from 'react-hook-form';
import type { AnyObjectSchema } from 'yup';
import { checkWith } from '../../forms/check.ts';
import { submitError } from '../login/submitError.ts';

/** A form with the server's rules (src/forms), which shows the server's answer on the fields or above the buttons. */
export function useAccountForm<T extends FieldValues>(schema: AnyObjectSchema, defaultValues: DefaultValues<T>, send: (values: T) => Promise<unknown>) {
  const form = useForm<T>({ resolver: checkWith<T>(schema), defaultValues });
  const [problem, setProblem] = useState<string | null>(null);
  const busy = form.formState.isSubmitting;
  const run = form.handleSubmit(async (values) => {
    setProblem(null);
    try {
      await send(values);
    } catch (error) {
      // In the order of the page, and only fields that are on it: a message for another one shows above the buttons.
      submitError(error, [...form.control._names.mount] as Array<Path<T>>, form.setError, setProblem);
    }
  });
  const errorOf = (name: Path<T>): string | undefined => form.getFieldState(name, form.formState).error?.message;
  /** A text field's props: its value, and its error or hint under it. */
  const field = (name: Path<T>, hint?: string) => ({ ...form.register(name), error: !!errorOf(name), helperText: errorOf(name) ?? hint });
  return {
    form, field, errorOf, problem, busy,
    onSubmit: (event: FormEvent) => {
      if (busy) event.preventDefault();
      else void run(event);
    },
  };
}

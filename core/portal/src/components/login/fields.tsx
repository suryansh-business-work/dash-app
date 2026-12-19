import Visibility from '@mui/icons-material/VisibilityOutlined';
import VisibilityOff from '@mui/icons-material/VisibilityOffOutlined';
import { Alert, Box, Button, FormHelperText, FormLabel, IconButton, InputAdornment, Link as MuiLink, OutlinedInput, type OutlinedInputProps } from '@mui/material';
import { useId, useState, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { textOn } from '../../../server/platform/loginPageRules.ts';

/** The smallest side of anything you can tap on these pages. */
export const TAP = 44;

type FieldProps = Readonly<Omit<OutlinedInputProps, 'error' | 'label'> & { label: string; error?: string | undefined; hint?: string }>;

/** A labelled field: the label stays above it, and its error (or hint) is read out with it and when it appears. */
export function AuthField({ label, error, hint, inputProps, ...input }: FieldProps) {
  const id = useId();
  const help = `${id}-help`;
  const message = error ?? hint;
  return (
    <Box>
      <FormLabel htmlFor={id} error={!!error} sx={{ display: 'block', mb: 1, fontSize: 15, lineHeight: 1.4, fontWeight: 600, color: 'text.primary', '&.Mui-focused': { color: 'text.primary' } }}>{label}</FormLabel>
      <OutlinedInput
        {...input} id={id} fullWidth error={!!error}
        inputProps={{ ...inputProps, 'aria-invalid': !!error, 'aria-describedby': message ? help : undefined }}
        // The border is darker than in the app's dense forms (3:1). 16px: smaller text makes phones zoom into the field.
        sx={{ minHeight: 50, '&:not(.Mui-focused):not(.Mui-error) .MuiOutlinedInput-notchedOutline': { borderColor: 'text.disabled' }, '& input': { fontSize: 16, py: 1.5 } }}
      />
      <FormHelperText id={help} error={!!error} aria-live="polite" sx={{ mx: 0, mt: 0.75, fontSize: 14, '&:empty': { m: 0 } }}>{message}</FormHelperText>
    </Box>
  );
}

/** A password field with a button to show or hide what is typed. */
export function PasswordField(props: FieldProps) {
  const [shown, setShown] = useState(false);
  return (
    <AuthField
      {...props} type={shown ? 'text' : 'password'}
      inputProps={{ autoCapitalize: 'none', autoCorrect: 'off', spellCheck: false, ...props.inputProps }}
      endAdornment={(
        <InputAdornment position="end">
          <IconButton edge="end" onClick={() => setShown(!shown)} aria-label={shown ? 'Hide password' : 'Show password'} sx={{ width: TAP, height: TAP }}>
            {shown ? <VisibilityOff fontSize="small" /> : <Visibility fontSize="small" />}
          </IconButton>
        </InputAdornment>
      )}
    />
  );
}

type SubmitProps = Readonly<{ busy?: boolean; busyLabel?: string; color?: string | undefined; type?: 'submit' | 'button'; onClick?: () => void; children: ReactNode }>;

/**
 * The form's main button, in the organization's colour when it has one. It stays focusable while it works, so the
 * keyboard does not lose its place; the form ignores a second submit.
 */
export function SubmitButton({ busy = false, busyLabel, color, type = 'submit', onClick, children }: SubmitProps) {
  return (
    <Button
      type={type} variant="contained" fullWidth aria-disabled={busy} onClick={onClick}
      sx={{
        minHeight: 50, fontSize: 16, border: 1, borderColor: color ? 'text.disabled' : 'transparent', ...(busy ? { opacity: 0.75, cursor: 'progress' } : {}),
        ...(color ? { bgcolor: color, color: textOn(color), '&:hover': { bgcolor: color, color: textOn(color), textDecoration: 'underline' } } : {}),
      }}
    >
      <span aria-live="polite">{busy ? busyLabel : children}</span>
    </Button>
  );
}

const linkSx = { display: 'inline-flex', alignItems: 'center', minHeight: TAP, minWidth: TAP, justifyContent: 'center', px: 0.5, fontSize: 15, fontWeight: 600, textDecoration: 'underline', color: 'text.primary', wordBreak: 'break-word' } as const;

/** A link with room for a finger. `to` stays in the app, `href` leaves it. */
export function AuthLink({ to, href, children }: Readonly<{ to?: string; href?: string; children: ReactNode }>) {
  return to ? <MuiLink component={Link} to={to} sx={linkSx}>{children}</MuiLink> : <MuiLink href={href} rel="noreferrer" sx={linkSx}>{children}</MuiLink>;
}

/** A link that belongs to the field above it, at its right edge. */
export function FieldLink({ children }: Readonly<{ children: ReactNode }>) {
  return <Box sx={{ display: 'flex', justifyContent: 'flex-end', mt: '-12px !important', mb: '-8px !important' }}>{children}</Box>;
}

/** A quiet line under the button, such as the way to another form. */
export function FormNote({ children }: Readonly<{ children: ReactNode }>) {
  return <Box sx={{ textAlign: 'center', fontSize: 15, color: 'text.secondary' }}>{children}</Box>;
}

/** What went wrong with the whole form. An alert, so it is read out as soon as it appears. */
export function FormError({ children }: Readonly<{ children: string | null }>) {
  return children ? <Alert severity="error" sx={{ fontSize: 15 }}>{children}</Alert> : null;
}

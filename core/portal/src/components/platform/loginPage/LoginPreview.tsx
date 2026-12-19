import { Box, Card, CardContent, Stack, ThemeProvider, ToggleButton, ToggleButtonGroup, Typography } from '@mui/material';
import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { LoginPanel, PublicLoginPage } from '../../../../server/platform/loginPageRules.ts';
import { createPortalTheme, type ThemeMode } from '../../../theme.ts';
import { useThemeMode } from '../../../themeMode.tsx';
import { SignInFooter, signInWords } from '../../AuthShell.tsx';
import { AuthField, AuthLink, FieldLink, FormNote, PasswordField, SubmitButton } from '../../login/fields.tsx';
import { LoginFrame } from '../../login/LoginFrame.tsx';

const SIZES = { desktop: { width: 1280, height: 820 }, phone: { width: 375, height: 760 } };

/** What visitors will see, drawn with the real login page's parts and shrunk to fit. Nothing in it can be used. */
export function LoginPreview({ page, standard }: Readonly<{ page: PublicLoginPage | null; standard?: LoginPanel }>) {
  const { mode: current } = useThemeMode();
  const [device, setDevice] = useState<keyof typeof SIZES>('desktop');
  const [mode, setMode] = useState<ThemeMode>(current);
  const theme = useMemo(() => createPortalTheme(mode), [mode]);
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const size = SIZES[device];
  const scale = Math.min(1, width / size.width, 640 / size.height);

  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    const observer = new ResizeObserver(() => setWidth(element.clientWidth));
    observer.observe(element);
    setWidth(element.clientWidth);
    return () => observer.disconnect();
  }, []);

  return (
    <Card>
      <CardContent>
        <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center', flexWrap: 'wrap', mb: 2.5 }}>
          <Typography variant="h6" component="h3" sx={{ flexGrow: 1 }}>Preview</Typography>
          <ToggleButtonGroup exclusive value={device} onChange={(_, value: keyof typeof SIZES | null) => value && setDevice(value)} aria-label="Preview size">
            <ToggleButton value="desktop">Desktop</ToggleButton>
            <ToggleButton value="phone">Phone</ToggleButton>
          </ToggleButtonGroup>
          <ToggleButtonGroup exclusive value={mode} onChange={(_, value: ThemeMode | null) => value && setMode(value)} aria-label="Preview theme">
            <ToggleButton value="light">Light</ToggleButton>
            <ToggleButton value="dark">Dark</ToggleButton>
          </ToggleButtonGroup>
        </Stack>
        <Box ref={box} sx={{ width: '100%', height: size.height * scale, overflow: 'hidden', display: 'flex', justifyContent: 'center' }}>
          <Box
            role="img" aria-label={`Preview of the login page on a ${device}`}
            sx={{ width: size.width * scale, height: size.height * scale, flexShrink: 0, overflow: 'hidden', outline: '1px solid', outlineColor: 'divider', outlineOffset: -1 }}
          >
            {width > 0 && (
              <Box inert sx={{ width: size.width, height: size.height, overflow: 'hidden', transform: `scale(${scale})`, transformOrigin: '0 0', colorScheme: mode }}>
                <ThemeProvider theme={theme}>
                  <LoginFrame
                    preview look={page} standard={standard} {...signInWords(page)} height={`${size.height}px`}
                    footer={<SignInFooter page={page} />}
                  >
                    <Stack spacing={2.5}>
                      <AuthField label="Email" autoComplete="off" />
                      <PasswordField label="Password" autoComplete="off" />
                      <FieldLink><AuthLink href="#">Forgot password?</AuthLink></FieldLink>
                      <SubmitButton type="button" color={page?.brandColor}>Sign in</SubmitButton>
                      {page?.showSignUp !== false && <FormNote>Invited, but no account yet? <AuthLink href="#">Create an account</AuthLink></FormNote>}
                    </Stack>
                  </LoginFrame>
                </ThemeProvider>
              </Box>
            )}
          </Box>
        </Box>
      </CardContent>
    </Card>
  );
}

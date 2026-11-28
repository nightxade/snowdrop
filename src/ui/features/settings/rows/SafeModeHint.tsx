import { useSnowdrop } from '@/ui/hooks';

/** How to start in safe mode (imported themes, Custom CSS and plugins off), for this build. */
export function SafeModeHint({ cause }: { cause: string }) {
  const { desktop } = useSnowdrop();
  return desktop !== null ? (
    <>
      If {cause} ever makes Snowdrop unusable, start it with <code>snowdrop --safe</code> to open it
      without imported themes, Custom CSS and plugins.
    </>
  ) : (
    <>
      If {cause} ever makes Snowdrop unusable, add <code>?safe=1</code> to the address to open it
      without imported themes, Custom CSS and plugins.
    </>
  );
}

import * as RadixDialog from '@radix-ui/react-dialog';
import { ChevronLeft, ChevronRight, Download, X } from 'lucide-react';
import { useLayoutEffect, useState, type KeyboardEvent } from 'react';
import { useChatCover } from '@/ui/hooks/useChatCover';
import { Button } from './Button';
import { IconButton } from './IconButton';
import { useOpenerFocus } from './openerFocus';
import { useStrayClick } from './strayClick';
import { SteadyVideo } from './SteadyVideo';
import styles from './Lightbox.module.css';

export interface LightboxItem {
  /** Render-only URL: used as an <img>/<video> source or <a download> target, never navigated to. */
  src: string;
  kind: 'image' | 'video';
  /** Accessible description, usually the file name. */
  alt: string;
  fileName?: string | undefined;
  /** Download link; omitted when the URL isn't safe to link to. */
  downloadHref?: string | undefined;
  width?: number | undefined;
  height?: number | undefined;
}

export interface LightboxProps {
  items: readonly LightboxItem[];
  index: number;
  onIndexChange: (index: number) => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** e.g. "Shared by Mira · Today at 14:02" */
  caption?: string | undefined;
  mediaStatus?: 'ready' | 'loading' | 'backfilling' | 'error' | 'unavailable';
  /** A few words for why loading/`mediaStatus === 'error'` failed; a generic fallback otherwise. */
  errorLabel?: string | undefined;
  onMediaError?: () => void;
  /** Omitted (no Retry button shown) when the failure is permanent. */
  onRetry?: (() => void) | undefined;
  /** The retry button's text; "Retry" by default. */
  retryLabel?: string | undefined;
}

/** Whether this element uses Left and Right itself (seeking, caret movement). */
function ownsArrowKeys(target: EventTarget): boolean {
  return (
    target instanceof HTMLElement &&
    (target.closest('video, audio, input, textarea, select') !== null || target.isContentEditable)
  );
}

/** Full-screen media viewer on the dialog primitive: ←/→ between items, Esc closes. */
export function Lightbox({
  items,
  index,
  onIndexChange,
  open,
  onOpenChange,
  caption,
  mediaStatus = 'ready',
  errorLabel,
  onMediaError,
  onRetry,
  retryLabel = 'Retry',
}: LightboxProps) {
  const item = items[index];
  const [stage, setStage] = useState<HTMLElement | null>(null);
  const focus = useOpenerFocus(open);
  const isStray = useStrayClick(open);
  // It hides the whole window, so the chat behind it is not being looked at (N4).
  useChatCover(open);
  const many = items.length > 1;
  const step = (delta: number) => {
    if (!many) return;
    onIndexChange((index + delta + items.length) % items.length);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    // A focused video seeks with Left and Right; text fields move their caret.
    if (ownsArrowKeys(event.target)) return;
    if (event.key === 'ArrowRight') {
      event.preventDefault();
      step(1);
    } else if (event.key === 'ArrowLeft') {
      event.preventDefault();
      step(-1);
    }
  };

  return (
    <RadixDialog.Root open={open} onOpenChange={onOpenChange}>
      <RadixDialog.Portal>
        <RadixDialog.Overlay className={styles.overlay} />
        <RadixDialog.Content
          className={styles.content}
          data-modal-dialog=""
          onKeyDown={onKeyDown}
          onOpenAutoFocus={(e) => {
            // Focus the viewer itself: a focused Close button would open its tooltip,
            // which then swallows the first Escape.
            e.preventDefault();
            (e.currentTarget as HTMLElement | null)?.focus();
          }}
          onCloseAutoFocus={(e) => {
            // Back to the thumbnail that opened it (the dialog had no Radix trigger).
            focus.closeFocus(e);
          }}
        >
          <RadixDialog.Title className={styles.title}>
            {item?.alt ?? 'Attachment'}
          </RadixDialog.Title>
          <RadixDialog.Description className={styles.caption}>
            {[caption, many ? `${index + 1} of ${items.length}` : null]
              .filter(Boolean)
              .join(' · ') || ' '}
          </RadixDialog.Description>
          <div className={styles.bar}>
            {item?.downloadHref && (
              <a
                className={styles.download}
                href={item.downloadHref}
                download={item.fileName ?? true}
                aria-label="Download"
                title="Download"
              >
                <Download size={20} aria-hidden />
              </a>
            )}
            <RadixDialog.Close asChild>
              <IconButton
                label="Close"
                icon={<X />}
                tooltipSide="bottom"
                className={styles.close}
              />
            </RadixDialog.Close>
          </div>
          <div
            ref={setStage}
            className={styles.stage}
            onClick={(e) => {
              // Clicking the backdrop around the media closes, like a scrim.
              if (e.target === e.currentTarget && !isStray(e.nativeEvent)) onOpenChange(false);
            }}
          >
            {mediaStatus !== 'ready' ? (
              <div role="status">
                <p>
                  {mediaStatus === 'loading'
                    ? 'Loading attachment…'
                    : mediaStatus === 'backfilling'
                      ? 'Getting it from your phone…'
                      : mediaStatus === 'unavailable'
                        ? 'Not available on this device'
                        : (errorLabel ?? "Couldn't load attachment")}
                </p>
                {mediaStatus === 'error' && onRetry && (
                  <Button onClick={onRetry}>{retryLabel}</Button>
                )}
              </div>
            ) : item?.kind === 'video' ? (
              <ViewerVideo key={item.src} item={item} stage={stage} onError={onMediaError} />
            ) : item ? (
              <img
                key={item.src}
                className={styles.media}
                src={item.src}
                onError={onMediaError}
                alt={item.alt}
                {...(item.width ? { width: item.width } : {})}
                {...(item.height ? { height: item.height } : {})}
                draggable={false}
              />
            ) : null}
          </div>
          {many && (
            <>
              <button
                type="button"
                className={styles.nav}
                data-side="prev"
                aria-label="Previous"
                onClick={() => {
                  step(-1);
                }}
              >
                <ChevronLeft size={28} aria-hidden />
              </button>
              <button
                type="button"
                className={styles.nav}
                data-side="next"
                aria-label="Next"
                onClick={() => {
                  step(1);
                }}
              >
                <ChevronRight size={28} aria-hidden />
              </button>
            </>
          )}
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}

interface Size {
  width: number;
  height: number;
}

/** The room inside `stage`, followed as the window changes. */
function useRoom(stage: HTMLElement | null): Size | null {
  const [room, setRoom] = useState<Size | null>(null);
  useLayoutEffect(() => {
    if (!stage) return;
    const measure = () => {
      const { paddingLeft, paddingRight, paddingTop, paddingBottom } = getComputedStyle(stage);
      const px = (value: string) => Number.parseFloat(value) || 0;
      const width = stage.clientWidth - px(paddingLeft) - px(paddingRight);
      const height = stage.clientHeight - px(paddingTop) - px(paddingBottom);
      setRoom((was) => (was?.width === width && was.height === height ? was : { width, height }));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(stage);
    return () => {
      observer.disconnect();
    };
  }, [stage]);
  return room;
}

/** `size`, made smaller if it must be to fit. */
function fit(size: Size, room: Size): Size {
  const scale = Math.min(1, room.width / size.width, room.height / size.height);
  // No room to speak of (not laid out): its own size.
  return scale > 0 ? { width: size.width * scale, height: size.height * scale } : size;
}

/**
 * Has its final size before the file has loaded; if the message did not say the size, it shows once it is known.
 * The size is worked out here: left to the element, it is 300 x 150 until the video (or a poster) has loaded.
 */
function ViewerVideo({
  item,
  stage,
  onError,
}: {
  item: LightboxItem;
  stage: HTMLElement | null;
  onError?: (() => void) | undefined;
}) {
  const [natural, setNatural] = useState<Size | null>(null);
  const room = useRoom(stage);
  const size =
    natural ?? (item.width && item.height ? { width: item.width, height: item.height } : undefined);
  return (
    <>
      <SteadyVideo
        className={styles.media}
        style={size && room ? fit(size, room) : { visibility: 'hidden' }}
        src={item.src}
        onError={() => onError?.()}
        onPicture={(video) => {
          if (video.videoWidth > 0 && video.videoHeight > 0)
            setNatural({ width: video.videoWidth, height: video.videoHeight });
        }}
        controls
        autoPlay
        aria-label={item.alt}
      />
      {!natural && (
        <p role="status" className={styles.loading}>
          Loading video…
        </p>
      )}
    </>
  );
}

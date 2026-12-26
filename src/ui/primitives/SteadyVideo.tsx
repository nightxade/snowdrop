import { useState, type ComponentProps, type SyntheticEvent } from 'react';
import styles from './SteadyVideo.module.css';

/** How often the engine may fail on one place of a file before the file is taken to be bad. */
const TRIES = 4;

export interface SteadyVideoProps extends Omit<ComponentProps<'video'>, 'src' | 'ref'> {
  src: string;
  /** Once: this file keeps failing. */
  onError?: () => void;
  /** There is a picture to show; `video.videoWidth` and `videoHeight` are known. */
  onPicture?: ((video: HTMLVideoElement) => void) | undefined;
}

/**
 * A `<video>` that loads its file again when the engine fails on it, going on from where it was.
 *
 * WebKitGTK now and then calls a good file invalid (`MEDIA_ERR_SRC_NOT_SUPPORTED`): the read it dropped for a seek
 * leaks into the next one, and the parser sees garbage. It gets more likely with the size (1 open in 10 at 40 MB), and
 * the same URL plays the next time. So an error means little until it repeats (docs/agents/DECISIONS.md, "Video").
 */
export function SteadyVideo(props: SteadyVideoProps) {
  return <Tries key={props.src} {...props} />;
}

function Tries({ onError, onPicture, onLoadedMetadata, className, ...rest }: SteadyVideoProps) {
  const [state, setState] = useState({ element: 0, failures: 0, at: 0 });
  const [picture, setPicture] = useState(false);

  const failed = (event: SyntheticEvent<HTMLVideoElement>) => {
    // Before its metadata is there an element is at 0, wherever it was to go on from.
    const at = event.currentTarget.currentTime || state.at;
    const failures = Math.abs(at - state.at) < 1 ? state.failures + 1 : 1;
    if (failures >= TRIES) {
      if (failures === TRIES) onError?.();
      setState({ ...state, failures });
      return;
    }
    setPicture(false);
    setState({ element: state.element + 1, failures, at });
  };

  return (
    <video
      key={state.element}
      {...rest}
      className={[styles.video, className].filter(Boolean).join(' ')}
      data-loading={picture ? undefined : ''}
      onError={failed}
      onLoadedMetadata={(event) => {
        if (state.at > 0) event.currentTarget.currentTime = state.at;
        onLoadedMetadata?.(event);
      }}
      onLoadedData={(event) => {
        setPicture(true);
        onPicture?.(event.currentTarget);
      }}
    />
  );
}

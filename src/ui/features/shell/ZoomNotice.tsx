import { useEffect } from 'react';
import { useStore } from 'zustand';
import { useStores } from '@/ui/hooks';
import styles from './ZoomNotice.module.css';

/** How long the level stays on screen after the last zoom step. */
export const ZOOM_NOTICE_MS = 1200;

/**
 * The zoom level, flashed at the bottom of the window after a zoom key or wheel step ("125%"). It never
 * takes focus or the pointer, and the region is always there so a screen reader announces each level.
 */
export function ZoomNotice() {
  const stores = useStores();
  const notice = useStore(stores.ui, (s) => s.zoomNotice);
  const id = notice?.id;
  useEffect(() => {
    if (id === undefined) return;
    const timer = setTimeout(() => {
      stores.ui.getState().hideZoomNotice();
    }, ZOOM_NOTICE_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [id, stores]);
  return (
    <div className={styles.region} role="status" aria-label="Zoom" data-snowdrop="zoom-notice">
      {notice && <span className={styles.pill}>{notice.percent}%</span>}
    </div>
  );
}

import { Archive, ArrowLeft, ChevronRight, Inbox } from 'lucide-react';
import { Fragment, useEffect, useId, useRef } from 'react';
import { useStore } from 'zustand';
import { markStartup } from '@/core/lib';
import { HOME, sessionSelectors, type HomeSection } from '@/core/stores';
import { useHandOffRow, useInView, useRovingFocus, useStores } from '@/ui/hooks';
import { EmptyState, fallbackFocus, IconButton, Scroller, Skeleton } from '@/ui/primitives';
import { CategoryHeader } from './CategoryHeader';
import { ConversationRow } from './ConversationRow';
import { useCategoryDrop } from './useCategoryDrop';
import { visibleIds } from './model';
import { SectionHeader } from './SectionHeader';
import { useRenderedOrder, useSidebarModel } from './useSidebarModel';
import { useScrollAnchor } from './useScrollAnchor';
import styles from './ConversationList.module.css';

export function ConversationList() {
  const stores = useStores();
  const ready = useStore(stores.session, sessionSelectors.ready);
  const { space, sections, archived, selected, catchingUp, attention } = useSidebarModel();
  const onKeyDown = useRovingFocus('vertical');
  // The archive is a view of its own, entered from the entry under the list; each space has its own.
  // Kept in the ui store, not here: the list is a new mount when the sidebar moves into the drawer
  // and back, and the archive stays open through that.
  const archiveOpenIn = useStore(stores.ui, (s) => s.archiveOpenIn);
  const setArchiveOpenIn = (open: string | null) => {
    stores.ui.getState().setArchiveOpenIn(open);
  };
  const archiveOpen = archiveOpenIn === space;
  const scrollerRef = useRef<HTMLDivElement | null>(null);
  const entryRef = useRef<HTMLButtonElement | null>(null);
  const backRef = useRef<HTMLButtonElement | null>(null);
  const focusAfterSwitch = useRef<'back' | 'entry' | null>(null);
  const baseId = useId();
  const drop = useCategoryDrop(space);
  const viewsById = useStore(stores.conversations, (s) => s.byId);
  useEffect(() => {
    if (ready) markStartup('conversation list shown');
  }, [ready]);
  // Moving between the list and its archive moves focus with it, so the keyboard isn't left on a button that is gone.
  useEffect(() => {
    const target = focusAfterSwitch.current;
    focusAfterSwitch.current = null;
    if (target === 'back') backRef.current?.focus();
    else if (target === 'entry') {
      // The entry is there only while something is archived (the last one may have been
      // unarchived from the view): then the first row, else the list's tab stop, else the fallback.
      const root = '[data-snowdrop="conversation-list"]';
      const el =
        entryRef.current ??
        document.querySelector<HTMLElement>(`${root} [data-row-id] [data-roving-item]`) ??
        document.querySelector<HTMLElement>(`${root} [data-roving-item][tabindex="0"]`) ??
        fallbackFocus();
      el?.focus();
    }
  }, [archiveOpen]);

  const variant = space === HOME ? 'home' : 'channel';
  // Rows that come or go above a scrolled list leave what it shows in place; a collapse or the
  // archive opening is the user's own change and is left alone.
  const anchor = useScrollAnchor(
    scrollerRef,
    `${space}|${archiveOpen}|${sections.map((s) => (s.collapsed ? 1 : 0)).join('')}`,
  );
  const rows = sections.map((section) => ({
    section,
    ids: visibleIds(section, selected, attention),
  }));
  const allIds = rows.flatMap((r) => r.ids);
  // Alt+↑/↓ walks what is shown here (see `useRenderedOrder`): the archive's rows while it is open.
  useRenderedOrder(space, archiveOpen ? archived : allIds);
  // A focused row that leaves (archived here, a chat deleted on the phone) hands focus to the next
  // row, else the previous, else the list's tab stop.
  useHandOffRow({
    ids: archiveOpen ? archived : allIds,
    scope: `${space}:${archiveOpen ? 'archive' : 'list'}`,
    identify: (el) =>
      el
        .closest('[data-snowdrop="conversation-list"] [data-row-id]')
        ?.getAttribute('data-row-id') ?? null,
    find: (id) =>
      document.querySelector<HTMLElement>(
        `[data-snowdrop="conversation-list"] [data-row-id="${CSS.escape(id)}"] [data-roving-item]`,
      ),
    tabStop: () =>
      document.querySelector<HTMLElement>(
        '[data-snowdrop="conversation-list"] [data-roving-item][tabindex="0"]',
      ),
  });

  // A list with no row showing (every category collapsed, nothing unread) has its first header as the tab stop.
  useHandOffRow({
    ids: archiveOpen ? [] : sections.map((section) => section.id),
    scope: `${space}:${archiveOpen ? 'archive' : 'headings'}`,
    identify: (el) =>
      el
        .closest('[data-snowdrop="section-header"]')
        ?.closest('[data-snowdrop="conversation-list"] [data-section-id]')
        ?.getAttribute('data-section-id') ?? null,
    find: (id) =>
      document.querySelector<HTMLElement>(
        `[data-snowdrop="conversation-list"] [data-section-id="${CSS.escape(id)}"] [data-snowdrop="section-header"] [data-roving-item]`,
      ),
    tabStop: () =>
      document.querySelector<HTMLElement>(
        '[data-snowdrop="conversation-list"] [data-roving-item][tabindex="0"]',
      ),
  });

  if (!ready) return <ListSkeleton />;

  // Exactly one row is reachable by Tab: the open conversation, else the first row.

  const tabStop = selected && allIds.includes(selected) ? selected : allIds[0];
  const headerStop = tabStop === undefined ? rows[0]?.section.id : undefined;

  const toggle = (sectionId: string) => {
    if (space === HOME) stores.spaces.getState().toggleHomeSection(sectionId as HomeSection);
    else stores.spaces.getState().toggleCategory(space, sectionId);
  };

  const isEmpty = sections.every((s) => s.ids.length === 0) && archived.length === 0;
  const rowVariant = space === HOME ? 'home' : 'channel';

  if (archiveOpen) {
    return (
      <Scroller
        ref={scrollerRef}
        className={styles.scroller}
        data-snowdrop="conversation-list"
        onScroll={anchor.onScroll}
      >
        <nav aria-label="Archived chats" onKeyDown={onKeyDown}>
          <div className={styles.archiveHeader}>
            <IconButton
              ref={backRef}
              size="sm"
              label="Back to conversations"
              icon={<ArrowLeft />}
              onClick={() => {
                focusAfterSwitch.current = 'entry';
                setArchiveOpenIn(null);
              }}
            />
            <h2 className={styles.archiveTitle}>Archived chats</h2>
          </div>
          {archived.length === 0 ? (
            <EmptyState size="sm" icon={<Archive />} title="No archived chats">
              Archive a chat from its menu to tuck it away here.
            </EmptyState>
          ) : (
            <>
              <p className={styles.archiveHint}>
                These chats are archived and will only appear in the list if new messages are
                received.
              </p>
              <ul className={styles.list}>
                {archived.map((id, i) => (
                  <ConversationRow
                    key={id}
                    id={id}
                    variant={rowVariant}
                    selected={id === selected}
                    tabStop={i === 0}
                  />
                ))}
              </ul>
            </>
          )}
        </nav>
      </Scroller>
    );
  }

  return (
    <Scroller
      ref={scrollerRef}
      className={styles.scroller}
      data-snowdrop="conversation-list"
      onScroll={anchor.onScroll}
    >
      <nav
        aria-label={space === HOME ? 'Home conversations' : 'Space conversations'}
        aria-busy={catchingUp}
        onKeyDown={onKeyDown}
      >
        {isEmpty && (
          <EmptyState size="sm" icon={<Inbox />} title="Nothing here yet">
            {space === HOME
              ? 'Conversations appear here as soon as someone messages you.'
              : 'Move a group here with right-click → Move to space.'}
          </EmptyState>
        )}
        {rows.map(({ section, ids }) => {
          const listId = `${baseId}-${section.id}`;
          const inSpace = space !== HOME;
          const line =
            inSpace && drop.indicator?.categoryId === section.id ? drop.indicator.index : -1;
          const dropLine = <li key="__drop" className={styles.dropLine} aria-hidden />;
          return (
            <section
              key={section.id}
              className={styles.section}
              data-section-id={section.id}
              aria-label={section.title}
              data-drop-active={line !== -1 ? '' : undefined}
              {...(inSpace ? drop.handlers(section.id, ids) : {})}
            >
              {inSpace ? (
                <CategoryHeader
                  spaceId={space}
                  categoryId={section.id}
                  title={section.title}
                  collapsed={section.collapsed}
                  controls={listId}
                  tabStop={section.id === headerStop}
                  onToggle={() => {
                    toggle(section.id);
                  }}
                />
              ) : (
                <SectionHeader
                  title={section.title}
                  collapsed={section.collapsed}
                  controls={listId}
                  tabStop={section.id === headerStop}
                  onToggle={() => {
                    toggle(section.id);
                  }}
                />
              )}
              <ul id={listId} className={styles.list}>
                {ids.map((id, i) => (
                  // Keyed on `id` alone (not wrapped per-index): a conversation keeps the
                  // same identity — and so the same mounted row, with its own render
                  // state (CatchUpTracker's frozen unread badge) — across reorders, e.g.
                  // when a new conversation is inserted ahead of it while catching up.
                  <Fragment key={id}>
                    {i === line && dropLine}
                    <ConversationRow
                      id={id}
                      variant={variant}
                      selected={id === selected}
                      tabStop={id === tabStop}
                      // Spaces: drag between categories or to another space. Home: groups to a space.
                      draggable={inSpace || viewsById[id]?.kind === 'group'}
                    />
                  </Fragment>
                ))}
                {line === ids.length && dropLine}
                {inSpace && ids.length === 0 && !section.collapsed && line === -1 && (
                  <li className={styles.emptyCategory}>
                    Drag conversations here, or use ⋯ → Move to category
                  </li>
                )}
              </ul>
            </section>
          );
        })}
        {archived.length > 0 && (
          <button
            ref={entryRef}
            type="button"
            className={styles.archiveEntry}
            data-roving-item
            tabIndex={allIds.length === 0 && rows.length === 0 ? 0 : -1}
            onClick={() => {
              focusAfterSwitch.current = 'back';
              setArchiveOpenIn(space);
            }}
          >
            <Archive size={16} aria-hidden />
            <span className={styles.archiveLabel}>Archived chats</span>
            <span className={styles.archiveCount} aria-label={`${archived.length} archived`}>
              {archived.length}
            </span>
            <ChevronRight size={14} aria-hidden />
          </button>
        )}
      </nav>
    </Scroller>
  );
}

export function ListSkeleton() {
  const [ref, inView] = useInView<HTMLDivElement>();
  return (
    <div
      ref={ref}
      className={styles.skeleton}
      aria-busy="true"
      aria-label="Loading conversations"
      data-shimmer={inView ? undefined : 'off'}
    >
      <Skeleton width={96} height={10} />
      {[0.72, 0.55, 0.8, 0.62, 0.48, 0.7, 0.58].map((w, i) => (
        <div key={i} className={styles.skeletonRow}>
          <Skeleton width={32} height={32} radius="full" />
          <div className={styles.skeletonText}>
            <Skeleton width={`${w * 100}%`} height={10} />
            <Skeleton width={`${w * 70}%`} height={8} />
          </div>
        </div>
      ))}
    </div>
  );
}

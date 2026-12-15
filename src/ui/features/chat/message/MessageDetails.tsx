import { useMemo } from 'react';
import { useStore } from 'zustand';
import {
  formatFullTimestamp,
  formatRemaining,
  initialsFor,
  isValidTimestamp,
  type Message,
} from '@/core/domain';
import {
  conversationsSelectors,
  contactsSelectors,
  sessionSelectors,
  UNKNOWN_CONTACT_NAME,
} from '@/core/stores';
import { useEffectivePrivacy, useSnowdrop } from '@/ui/hooks';
import { Modal } from '@/ui/primitives';
import { useMinuteClock } from '../lib/useMinuteClock';
import { formatBytes } from '../lib/attachments';
import { ChatAvatar } from './ChatAvatar';
import styles from './MessageDetails.module.css';

interface DetailRow {
  id: string;
  name: string;
  color: string;
  /** The full date and time of this person's step ("Wednesday, 10 June 2026 at 14:02"), or why not. */
  when: string;
}

interface DetailGroup {
  title: string;
  rows: DetailRow[];
}

/**
 * "Message details", the fields Signal Desktop's own screen has for a message: when it was sent, when
 * this device received it (a message from someone else), when it disappears, who it is from (someone
 * else's) or the per-recipient breakdown (yours: read, delivered, sent, not delivered, the same four
 * buckets, in the same order, each with its time), and the files it carries with their name, size and
 * type. Every time is written in full, in the clock format the user chose.
 */
export function MessageDetails({
  message: m,
  onOpenChange,
}: {
  message: Message;
  onOpenChange: (open: boolean) => void;
}) {
  const { stores } = useSnowdrop();
  const byId = useStore(stores.contacts, contactsSelectors.byId);
  const selfId = useStore(stores.session, sessionSelectors.selfId);
  const conversation = useStore(
    stores.conversations,
    conversationsSelectors.conversation(m.conversationId),
  );
  const clock24h = useStore(stores.settings, (s) => s.appearance.clock24h);
  const now = useMinuteClock();
  // With read receipts off Signal shows no one's read marks: they count as delivered.
  const showRead = useEffectivePrivacy().showReadReceipts;
  const own = selfId !== null && m.authorId === selfId;
  const full = (at: number) => formatFullTimestamp(at, { clock24h });
  const disappearsIn = m.expiresAt === undefined ? '' : formatRemaining(m.expiresAt - now);

  const groups = useMemo((): DetailGroup[] => {
    const when = (at: number) => formatFullTimestamp(at, { clock24h });
    const person = (id: string, at = ''): DetailRow => {
      const contact = byId[id];
      return {
        id,
        name: contact?.name ?? UNKNOWN_CONTACT_NAME,
        color: contact?.color ?? 'var(--snowdrop-avatar-1)',
        when: at,
      };
    };
    // Someone else's message: who it is from.
    if (!own) return [{ title: 'From', rows: [person(m.authorId)] }];
    const recipients = (conversation?.memberIds ?? []).filter((id) => id !== m.authorId);
    const failed = new Set(m.failedRecipients ?? []);
    const buckets: Record<'read' | 'delivered' | 'sent' | 'notDelivered', DetailRow[]> = {
      read: [],
      delivered: [],
      sent: [],
      notDelivered: [],
    };
    for (const id of recipients) {
      if (failed.has(id)) {
        buckets.notDelivered.push(person(id, "Couldn't deliver"));
        continue;
      }
      const receipt = m.receipts?.[id];
      if (receipt?.status === 'read' && showRead) {
        buckets.read.push(person(id, when(receipt.at)));
      } else if (receipt?.status === 'delivered' || receipt?.status === 'read') {
        buckets.delivered.push(person(id, when(receipt.at)));
      } else {
        buckets.sent.push(person(id, when(m.sentAt)));
      }
    }
    return [
      { title: 'Read by', rows: buckets.read },
      { title: 'Delivered to', rows: buckets.delivered },
      { title: 'Sent to', rows: buckets.sent },
      { title: 'Not delivered', rows: buckets.notDelivered },
    ].filter((g) => g.rows.length > 0);
  }, [
    conversation,
    byId,
    own,
    m.authorId,
    m.failedRecipients,
    m.receipts,
    m.sentAt,
    clock24h,
    showRead,
  ]);

  return (
    <Modal open onOpenChange={onOpenChange} title="Message details" size="sm">
      <dl className={styles.facts}>
        <Fact label="Sent" value={full(m.sentAt)} />
        {!own && isValidTimestamp(m.receivedAt) && (
          <Fact label="Received" value={full(m.receivedAt)} />
        )}
        {disappearsIn !== '' && <Fact label="Disappears in" value={disappearsIn} />}
      </dl>
      {groups.map((group) => (
        <section key={group.title} className={styles.group}>
          <h3 className={styles.heading}>{group.title}</h3>
          <ul className={styles.list}>
            {group.rows.map((row) => (
              <li key={row.id} className={styles.row}>
                <ChatAvatar
                  contactId={row.id}
                  conversationId={m.conversationId}
                  fallback={initialsFor(row.name)}
                  color={row.color}
                  size={32}
                />
                <span className={styles.who}>
                  <span className={styles.name}>{row.name}</span>
                  <span className={styles.when}>{row.when}</span>
                </span>
              </li>
            ))}
          </ul>
        </section>
      ))}
      {m.attachments.length > 0 && (
        <section className={styles.group}>
          <h3 className={styles.heading}>Files</h3>
          <ul className={styles.list}>
            {m.attachments.map((a) => (
              <li key={a.id} className={styles.file}>
                {a.fileName !== undefined && a.fileName !== '' && (
                  <span className={styles.fileName}>{a.fileName}</span>
                )}
                <span className={styles.fileMeta}>
                  {[a.contentType, formatBytes(a.size)].filter((part) => part !== '').join(' · ')}
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
    </Modal>
  );
}

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className={styles.fact}>
      <dt className={styles.factLabel}>{label}</dt>
      <dd className={styles.factValue}>{value}</dd>
    </div>
  );
}

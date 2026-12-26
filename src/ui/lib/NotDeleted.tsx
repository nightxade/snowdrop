import styles from './NotDeleted.module.css';

/**
 * What an erase or a sign-out could not delete (`EraseResult.failures`): shown before the restart, because
 * nothing mentions it afterwards.
 */
export function NotDeleted({ failures }: { failures: readonly string[] }) {
  if (failures.length === 0) return null;
  return (
    <div className={styles.box} role="alert">
      <p>Some things could not be deleted. After the restart, delete them yourself:</p>
      <ul className={styles.list}>
        {failures.map((failure) => (
          <li key={failure}>{failure}</li>
        ))}
      </ul>
    </div>
  );
}

import { RotateCcw } from 'lucide-react';
import { useRef, useState } from 'react';
import { useStore } from 'zustand';
import type { PluginDefinition } from '@/core/plugins';
import { useStores } from '@/ui/hooks';
import { Button, ConfirmDialog, Modal } from '@/ui/primitives';
import { PluginSettingsForm } from './PluginSettingsForm';

export function PluginSettingsModal({
  plugin,
  onClose,
}: {
  plugin: PluginDefinition;
  onClose: () => void;
}) {
  const stores = useStores();
  // Hidden keys are the plugin's own state; they are neither a change to reset nor reset.
  const hidden = Object.entries(plugin.settings ?? {})
    .filter(([, def]) => def.hidden)
    .map(([key]) => key);
  const isCustomised = (s: ReturnType<typeof stores.settings.getState>) =>
    Object.keys(s.plugins[plugin.id]?.settings ?? {}).some((key) => !hidden.includes(key));
  const customised = useStore(stores.settings, isCustomised);
  const customisedNow = () => isCustomised(stores.settings.getState());
  const [confirming, setConfirming] = useState(false);
  const done = useRef<HTMLButtonElement>(null);
  return (
    <Modal
      open
      size="lg"
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={plugin.name}
      description="Changes apply immediately."
      footer={
        <>
          <Button
            variant="ghost"
            icon={<RotateCcw size={16} />}
            disabled={!customised}
            // Several settings go back at once, with no Undo: ask first (T21).
            onClick={() => {
              setConfirming(true);
            }}
          >
            Reset to defaults
          </Button>
          <Button ref={done} variant="primary" onClick={onClose}>
            Done
          </Button>
        </>
      }
    >
      <PluginSettingsForm plugin={plugin} />
      {confirming && (
        <ConfirmDialog
          title={`Reset ${plugin.name} settings?`}
          description="Every setting you changed here goes back to its default."
          confirmLabel="Reset"
          danger
          // Reset to defaults goes inert once it has run (nothing left to reset): focus moves to Done.
          returnFocus={() => (customisedNow() ? undefined : done.current)}
          run={() => {
            stores.settings.getState().resetPluginSettings(plugin.id, hidden);
            return Promise.resolve(null);
          }}
          onClose={() => {
            setConfirming(false);
          }}
        />
      )}
    </Modal>
  );
}

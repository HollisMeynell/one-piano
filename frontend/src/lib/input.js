import { derived, get, writable } from 'svelte/store';
import { isPedal, isPlayableNote } from './music.js';

const STORAGE_KEY = 'piano.shortcuts.v1';
const DEFAULT_KEYS = [
  'KeyA', 'KeyW', 'KeyS', 'KeyE', 'KeyD', 'KeyF', 'KeyT', 'KeyG', 'KeyY', 'KeyH',
  'KeyU', 'KeyJ', 'KeyK', 'KeyO', 'KeyL', 'KeyP', 'Semicolon', 'Quote',
];
const LABELS = {
  Semicolon: ';', Quote: "'", Space: '空格', Comma: ',', Period: '.', Slash: '/',
  BracketLeft: '[', BracketRight: ']', Minus: '-', Equal: '=', Backquote: '`', Backslash: '\\',
};

function defaultKeys() {
  return new Map(DEFAULT_KEYS.map((code, index) => [code, 60 + index]));
}

function loadKeys() {
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE_KEY));
    if (Array.isArray(saved) && saved.every(([code, id]) =>
      typeof code === 'string' && (isPlayableNote(id) || isPedal(id)))) return new Map(saved);
  } catch {}
  return defaultKeys();
}

function pointerVelocity(element, y) {
  const rect = element.getBoundingClientRect();
  const depth = Math.max(0, Math.min(1, (y - rect.top) / rect.height));
  return Math.round(30 + depth * 70);
}

export function createControls({ onPress, onRelease, onReset }) {
  const holders = new Map();
  const counts = new Map();
  const shortcuts = writable(loadKeys());
  const binding = writable(null);
  const labels = derived(shortcuts, (keys) => new Map([...keys].map(([code, id]) =>
    [id, LABELS[code] || code.replace(/^(Key|Digit)/, '')])));
  let listening = false;

  function change(holder, kind, id, element, y) {
    if (holder.kind === kind && holder.id === id) return;

    if (holder.kind) {
      const previous = `${holder.kind}:${holder.id}`;
      const remaining = (counts.get(previous) || 1) - 1;
      if (remaining > 0) counts.set(previous, remaining);
      else {
        counts.delete(previous);
        onRelease(holder.kind, holder.id);
      }
    }

    holder.kind = kind;
    holder.id = id;
    if (kind) {
      const target = `${kind}:${id}`;
      const count = counts.get(target) || 0;
      counts.set(target, count + 1);
      if (count === 0) {
        const velocity = kind === 'key' && element ? pointerVelocity(element, y) : undefined;
        onPress(kind, id, velocity);
      }
    }
  }

  function begin(origin, kind, id, event) {
    if (holders.has(origin)) return;
    const element = event?.currentTarget;
    const holder = { kind: null, id: null, element, pointerId: event?.pointerId ?? null };
    holders.set(origin, holder);
    change(holder, kind, id, element, event?.clientY);
  }

  function release(origin) {
    const holder = holders.get(origin);
    if (!holder) return;

    change(holder, null, null);
    holders.delete(origin);
    if (holder.pointerId !== null && holder.element?.hasPointerCapture?.(holder.pointerId)) {
      holder.element.releasePointerCapture(holder.pointerId);
    }
  }

  function pointerDown(event, kind, id) {
    if (event.button !== 0) return;
    event.preventDefault();
    const element = event.currentTarget;
    begin(`pointer:${event.pointerId}`, kind, id, event);
    try {
      element.setPointerCapture?.(event.pointerId);
    } catch {
      // 窗口级释放事件仍处理不支持或已取消的指针.
    }
  }

  function pointerMove(event) {
    const holder = holders.get(`pointer:${event.pointerId}`);
    if (!holder) return;

    const target = document.elementFromPoint(event.clientX, event.clientY)?.closest('[data-control-kind]');
    if (!target) {
      change(holder, null, null);
      return;
    }

    const kind = target.dataset.controlKind;
    const id = kind === 'key' ? Number(target.dataset.note) : target.dataset.pedal;
    if (kind !== 'key' && kind !== 'pedal') return;
    change(holder, kind, id, target, event.clientY);
  }

  function pointerEnd(event) {
    release(`pointer:${event.pointerId}`);
  }

  function bindShortcut(event, id, name) {
    event.preventDefault();
    if (event.pointerType === 'touch' || event.sourceCapabilities?.firesTouchEvents) return;
    binding.set({ id, name });
  }

  function saveKeys(keys) {
    shortcuts.set(keys);
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify([...keys]));
    } catch {}
  }

  function cancelBinding() {
    binding.set(null);
  }

  function shortcutDown(event) {
    const { code } = event;
    if (!code || code === 'Unidentified' || event.isComposing) return;
    const pending = get(binding);
    const keys = get(shortcuts);
    if (pending) {
      event.preventDefault();
      event.stopPropagation();
      if (event.repeat) return;
      cancelBinding();
      if (code === 'Escape') return;
      const next = new Map([...keys].filter(([, id]) => id !== pending.id));
      if (code !== 'Delete' && code !== 'Backspace') next.set(code, pending.id);
      saveKeys(next);
      return;
    }

    const id = keys.get(code);
    if (id === undefined || event.target.isContentEditable || event.target.matches?.('textarea, input:not([type=range]), select')) return;
    for (const modifier of ['Control', 'Meta', 'Alt']) {
      if (event.getModifierState(modifier) && !code.startsWith(modifier) &&
        !holders.has(`shortcut:${modifier}Left`) && !holders.has(`shortcut:${modifier}Right`)) return;
    }
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) begin(`shortcut:${code}`, typeof id === 'number' ? 'key' : 'pedal', id);
  }

  function shortcutUp(event) {
    release(`shortcut:${event.code}`);
  }

  function keyboardDown(event, kind, id) {
    if (!['Enter', 'NumpadEnter', 'Space'].includes(event.code) && !['Enter', ' '].includes(event.key)) return;
    event.preventDefault();
    if (event.repeat) return;
    begin(`keyboard:${kind}:${id}:${event.code || event.key}`, kind, id);
  }

  function keyboardUp(event, kind, id) {
    if (!['Enter', 'NumpadEnter', 'Space'].includes(event.code) && !['Enter', ' '].includes(event.key)) return;
    event.preventDefault();
    release(`keyboard:${kind}:${id}:${event.code || event.key}`);
  }

  function releaseKeyboard(kind, id) {
    for (const [origin, holder] of holders) {
      if (origin.startsWith('keyboard:') && holder.kind === kind && holder.id === id) release(origin);
    }
  }

  function releaseAll() {
    cancelBinding();
    for (const origin of [...holders.keys()]) release(origin);
    counts.clear();
    onReset();
  }

  function handleBlur() {
    releaseAll();
  }

  function handleVisibility() {
    if (document.hidden) releaseAll();
  }

  function listen() {
    if (listening) return;
    listening = true;
    window.addEventListener('keydown', shortcutDown, true);
    window.addEventListener('keyup', shortcutUp, true);
    window.addEventListener('pointerdown', cancelBinding, true);
    window.addEventListener('pointerup', pointerEnd);
    window.addEventListener('pointercancel', pointerEnd);
    window.addEventListener('blur', handleBlur);
    window.addEventListener('pagehide', handleBlur);
    window.addEventListener('orientationchange', handleBlur);
    document.addEventListener('visibilitychange', handleVisibility);
  }

  function destroy() {
    releaseAll();
    if (!listening) return;
    listening = false;
    window.removeEventListener('keydown', shortcutDown, true);
    window.removeEventListener('keyup', shortcutUp, true);
    window.removeEventListener('pointerdown', cancelBinding, true);
    window.removeEventListener('pointerup', pointerEnd);
    window.removeEventListener('pointercancel', pointerEnd);
    window.removeEventListener('blur', handleBlur);
    window.removeEventListener('pagehide', handleBlur);
    window.removeEventListener('orientationchange', handleBlur);
    document.removeEventListener('visibilitychange', handleVisibility);
  }

  return {
    labels,
    binding,
    bindShortcut,
    resetKeys: () => saveKeys(defaultKeys()),
    pointerDown,
    pointerMove,
    pointerEnd,
    keyboardDown,
    keyboardUp,
    releaseKeyboard,
    listen,
    destroy,
  };
}

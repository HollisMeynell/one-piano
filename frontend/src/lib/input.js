export function createControls({ onPress, onRelease, onReset }) {
  const holders = new Map();
  const counts = new Map();
  let listening = false;

  function change(holder, kind, id) {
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
      if (count === 0) onPress(kind, id);
    }
  }

  function begin(origin, kind, id, element, pointerId = null) {
    if (holders.has(origin)) return;
    const holder = { kind: null, id: null, element, pointerId };
    holders.set(origin, holder);
    change(holder, kind, id);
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
    if (event.pointerType === 'mouse' && event.button !== 0) return;
    event.preventDefault();
    const element = event.currentTarget;
    begin(`pointer:${event.pointerId}`, kind, id, element, event.pointerId);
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
    change(holder, kind, id);
  }

  function pointerEnd(event) {
    release(`pointer:${event.pointerId}`);
  }

  function keyboardDown(event, kind, id) {
    if (!['Enter', 'NumpadEnter', 'Space'].includes(event.code) && !['Enter', ' '].includes(event.key)) return;
    event.preventDefault();
    if (event.repeat) return;
    begin(`keyboard:${kind}:${id}:${event.code || event.key}`, kind, id, event.currentTarget);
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
    window.removeEventListener('pointerup', pointerEnd);
    window.removeEventListener('pointercancel', pointerEnd);
    window.removeEventListener('blur', handleBlur);
    window.removeEventListener('pagehide', handleBlur);
    window.removeEventListener('orientationchange', handleBlur);
    document.removeEventListener('visibilitychange', handleVisibility);
  }

  return {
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

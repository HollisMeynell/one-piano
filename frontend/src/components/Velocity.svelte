<script>
  export let value;
  let drag;
  let input;

  function begin(event) {
    if (event.button !== 0 || drag) return;
    event.preventDefault();
    input.focus({ preventScroll: true });
    event.currentTarget.setPointerCapture(event.pointerId);
    drag = { id: event.pointerId, x: event.clientX, y: event.clientY, value };
  }

  function adjust(event) {
    if (drag?.id !== event.pointerId) return;
    const delta = event.clientX - drag.x + drag.y - event.clientY;
    value = Math.max(1, Math.min(127, Math.round(drag.value + delta)));
  }
</script>

<div class="velocity" title="向上或向右拖动增大力度">
  <span class="dial" style={`--angle: ${(value - 1) * 270 / 126}deg`}
    on:pointerdown={begin} on:pointermove={adjust}
    on:lostpointercapture={() => drag = null} on:contextmenu={(event) => event.preventDefault()}>
    <input type="range" min="1" max="127" bind:this={input} bind:value aria-label="电脑键盘力度" />
  </span>
  键盘力度 {value}
</div>

<style>
  .velocity {
    display: grid;
    justify-items: center;
    flex: none;
    gap: 4px;
    margin-right: auto;
    color: #d6d9d8;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
    user-select: none;
    -webkit-user-select: none;
    -webkit-touch-callout: none;
  }

  .dial {
    position: relative;
    width: clamp(44px, 12dvh, 62px);
    aspect-ratio: 1;
    border-radius: 50%;
    touch-action: none;
    cursor: ns-resize;
    background: conic-gradient(from 225deg, var(--web-color) var(--angle), #555d66 0 270deg, transparent 0);
  }

  .dial::before {
    content: '';
    position: absolute;
    inset: 4px;
    border-radius: inherit;
    background: linear-gradient(#fff 0 0) center 4px / 3px 24% no-repeat, #343b44;
    transform: rotate(calc(var(--angle) - 135deg));
  }

  .dial:focus-within {
    outline: 2px solid #9ab8db;
    outline-offset: 2px;
  }

  input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    opacity: 0;
    pointer-events: none;
  }
</style>

<script>
  import { PEDALS } from '../lib/music.js';

  export let sources;
  export let controls;
  const { labels, binding } = controls;
</script>

<div class="pedals" role="group" aria-label="三踏板">
  {#each PEDALS as pedal (pedal.id)}
    <button
      type="button"
      class="pedal-button"
      class:pressed={sources.has(pedal.id)}
      class:web={sources.get(pedal.id) === 'web'}
      class:physical={sources.get(pedal.id) === 'physical'}
      class:binding={$binding?.id === pedal.id}
      data-control-kind="pedal"
      data-pedal={pedal.id}
      aria-label={`${pedal.label}踏板${sources.has(pedal.id) ? ', 已按下' : ''}`}
      aria-pressed={sources.has(pedal.id)}
      title={`${pedal.label}踏板 / 右键设置快捷键`}
      on:pointerdown={(event) => controls.pointerDown(event, 'pedal', pedal.id)}
      on:pointermove={controls.pointerMove}
      on:lostpointercapture={controls.pointerEnd}
      on:keydown={(event) => controls.keyboardDown(event, 'pedal', pedal.id)}
      on:keyup={(event) => controls.keyboardUp(event, 'pedal', pedal.id)}
      on:blur={() => controls.releaseKeyboard('pedal', pedal.id)}
      on:contextmenu={(event) => controls.bindShortcut(event, pedal.id, `${pedal.label}踏板`)}
    >
      <span class="pedal-light" aria-hidden="true"></span>
      <svg class="pedal-illustration" viewBox="0 0 112 56" aria-hidden="true">
        <path class="pedal-stem" d="M49 29 L53 5 Q56 1 59 5 L63 29 Z" />
        <ellipse class="pedal-base" cx="56" cy="36" rx="31" ry="12" />
        <path class="pedal-top" d="M30 29 Q32 22 42 22 H70 Q80 22 82 29 L88 38 Q89 45 77 47 H35 Q23 45 24 38 Z" />
        <path class="pedal-shine" d="M36 29 H76" />
      </svg>
      <span class="pedal-label">{pedal.label} {$labels.get(pedal.id) ?? ''}</span>
    </button>
  {/each}
</div>

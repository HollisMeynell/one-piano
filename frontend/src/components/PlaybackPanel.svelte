<script>
  import { onMount } from 'svelte';
  import { formatTime, importErrorText, PLAYBACK_LABELS } from '../lib/playback.js';

  export let playback;
  export let recording = false;
  let recordingPending = false;
  export let connection;
  export let received;
  export let onImport;
  export let onAction;

  let fileInput;
  let importing = false;
  let importError = '';
  let actionError = '';
  let importController;
  let destroyed = false;
  let preview = null;
  let start = null;
  let track;

  $: canControl = connection === 'connected' && received && !importing;
  $: canPlay = canControl && ['ready', 'finished'].includes(playback.status);
  $: canPause = canControl && playback.status === 'playing';
  $: canResume = canControl && playback.status === 'paused';
  $: canStop = canControl && ['playing', 'paused'].includes(playback.status);
  $: progressMax = Math.max(1, playback.durationMs);
  $: progressValue = preview ?? Math.min(playback.positionMs, progressMax);
  $: canSeek = canControl && playback.durationMs > 0;
  $: loop = playback.loopRange;
  $: markerA = loop?.startMs ?? start;
  $: if (track !== playback.title || !canSeek) {
    track = playback.title;
    preview = null;
    start = null;
  }
  $: if (loop) start = null;

  function seek(event) {
    sendAction('seek', { positionMs: event.currentTarget.valueAsNumber });
    preview = null;
  }

  function loopTime(ms) {
    return `${formatTime(ms)}.${Math.floor(ms % 1000 / 100)}`;
  }

  async function toggleRecording() {
    const action = recording ? 'stop' : 'start';
    recordingPending = true;
    actionError = '';
    try {
      const response = await fetch(`/api/recording/${action}`, { method: 'POST' });
      if (!response.ok) throw new Error(await response.text());
      if (action === 'stop') {
        const link = document.createElement('a');
        link.href = URL.createObjectURL(await response.blob());
        link.download = `recording-${Date.now()}.json`;
        link.click();
        setTimeout(() => URL.revokeObjectURL(link.href), 1000);
      }
    } catch (error) {
      actionError = error.message || '录制操作失败';
    } finally {
      recordingPending = false;
    }
  }

  async function importFile(event) {
    const input = event.currentTarget;
    const file = input.files?.[0];
    input.value = '';
    if (!file || importing) return;
    if (file.size > 4 * 1024 * 1024) {
      importError = '文件过大, 请选择不超过 4 MB 的 JSON 文件.';
      return;
    }

    importing = true;
    importError = '';
    actionError = '';
    const controller = new AbortController();
    importController = controller;

    try {
      const response = await fetch('/api/playback', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: file,
        signal: controller.signal,
      });
      const responseText = await response.text();
      if (!response.ok) throw new Error(importErrorText(responseText));

      let result;
      try {
        // 只解析服务端响应, 文件内容原样提交.
        result = JSON.parse(responseText);
      } catch {
        throw new Error('导入响应不是有效 JSON.');
      }
      if (typeof result?.title !== 'string' || !Number.isFinite(result.durationMs) || result.durationMs < 0) {
        throw new Error('导入响应缺少乐曲信息.');
      }
      if (!destroyed) onImport({ title: result.title, durationMs: result.durationMs });
    } catch (error) {
      if (error.name !== 'AbortError') {
        importError = error instanceof TypeError
          ? '无法连接后端, 请稍后重试.'
          : error instanceof Error ? error.message : '导入失败, 请重试.';
      }
    } finally {
      if (importController === controller) {
        importing = false;
        importController = undefined;
      }
    }
  }

  function sendAction(action, params) {
    actionError = onAction(action, params) ? '' : '同步未连接, 请稍后重试.';
  }

  onMount(() => () => {
    destroyed = true;
    importController?.abort();
  });
</script>

<section class="playback-panel" aria-label="乐曲播放">
  <div class="playback-file">
    <button
      type="button"
      class="import-button"
      class:recording
      disabled={!canControl || recordingPending}
      on:click={toggleRecording}
    >
      {recording ? '结束录制并下载' : '开始录制'}
    </button>
    <input
      class="file-input"
      type="file"
      accept=".json,application/json"
      bind:this={fileInput}
      on:change={importFile}
    />
    <button
      type="button"
      class="import-button"
      disabled={importing}
      on:click={() => fileInput.click()}
      aria-label="导入 JSON 乐曲文件"
    >
      <span class="import-mark" aria-hidden="true">+</span>
      {importing ? '导入中' : '导入 JSON'}
    </button>
    <div class="playback-description">
      <span class="playback-label">乐曲</span>
      <strong title={playback.title}>{playback.title || (playback.status === 'empty' ? '未导入' : '未命名乐曲')}</strong>
    </div>
    {#if importing || playback.status !== 'empty'}
      <span class="playback-status" data-status={importing ? 'importing' : playback.status} aria-live="polite">
        {importing ? '导入中' : PLAYBACK_LABELS[playback.status]}
      </span>
    {/if}
  </div>

  <div class="playback-controls" role="group" aria-label="播放控制">
    <button type="button" class="play-button" disabled={!canPlay} on:click={() => sendAction('play')}>播放</button>
    <button type="button" disabled={!canPause} on:click={() => sendAction('pause')}>暂停</button>
    <button type="button" disabled={!canResume} on:click={() => sendAction('resume')}>继续</button>
    <button type="button" disabled={!canStop} on:click={() => sendAction('stop')}>停止</button>
  </div>

  <div class="playback-timeline">
    <span class="playback-time">{formatTime(progressValue)}</span>
    <div class="seek-track">
      <input
        type="range"
        min="0"
        max={progressMax}
        value={progressValue}
        disabled={!canSeek}
        on:input={(event) => preview = event.currentTarget.valueAsNumber}
        on:change={seek}
        on:pointercancel={() => preview = null}
        aria-label="播放进度"
        aria-valuetext={`${formatTime(progressValue)} / ${formatTime(playback.durationMs)}`}
      />
      {#if markerA !== null}
        <div class="loop-guide" aria-hidden="true">
          <div class="loop-span" style:left={`${100 * markerA / progressMax}%`}
            style:width={`${loop ? 100 * (loop.endMs - markerA) / progressMax : 0}%`}>
            <span class="mark-a">A</span>
            {#if loop}<span class="mark-b">B</span>{/if}
          </div>
        </div>
      {/if}
    </div>
    <span class="playback-time">{formatTime(playback.durationMs)}</span>
  </div>

  <div class="playback-controls practice" role="group" aria-label="区间循环与调速">
    {#if loop}
      <button disabled={!canSeek} on:click={() => sendAction('loop', { range: null })}>
        取消循环 {loopTime(loop.startMs)} - {loopTime(loop.endMs)}
      </button>
    {:else if start !== null}
      <button disabled={!canSeek} on:click={() => start = null}>取消 A {loopTime(start)}</button>
      <button disabled={!canSeek || progressValue < start + 100}
        on:click={() => sendAction('loop', { range: { startMs: start, endMs: progressValue } })}>设 B 循环</button>
    {:else}
      <button disabled={!canSeek || progressValue + 100 > playback.durationMs}
        on:click={() => start = progressValue}>循环起点 A</button>
    {/if}
    <select aria-label="播放速度" disabled={!canSeek} value={playback.speedPercent}
      on:change={(event) => sendAction('speed', { speedPercent: Number(event.currentTarget.value) })}>
      {#each [25, 50, 75, 90, 100, 110, 125, 150, 175, 200] as speed}
        <option value={speed}>{speed / 100}x</option>
      {/each}
    </select>
  </div>

  {#if actionError || importError}
    <p class="playback-error" role="alert">{actionError || importError}</p>
  {/if}
</section>

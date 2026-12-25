<script>
  export let connection;
  export let state;
  export let received;

  const connectionLabels = {
    connecting: '连接中',
    connected: '已连接',
    reconnecting: '重连中',
  };
</script>

<div class="status-panel" aria-label="连接与灯状态" aria-live="polite">
  <div class="status-item">
    <span class="status-label">后端同步</span>
    <span class="status-value" class:online={connection === 'connected'} class:waiting={connection !== 'connected'}>
      <span class="status-dot" aria-hidden="true"></span>
      {connectionLabels[connection]}
    </span>
  </div>
  <div class="status-item">
    <span class="status-label">MIDI 钢琴</span>
    <span class="status-value" class:online={received && state.connected} class:waiting={!received}>
      <span class="status-dot" aria-hidden="true"></span>
      {received ? (state.connected ? '已连接' : '未连接') : '等待状态'}
    </span>
  </div>
  <div class="status-item">
    <span class="status-label">硬件灯</span>
    <span class="status-value" class:online={received && state.lights} class:waiting={!received}>
      <span class="status-dot" aria-hidden="true"></span>
      {received ? (state.lights ? '可用' : '不可用') : '等待状态'}
    </span>
  </div>
</div>

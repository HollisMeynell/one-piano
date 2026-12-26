# The ONE 钢琴网页控制

浏览器显示 88 键钢琴与三个踏板, 实体演奏和网页操作实时同步. Rust 服务监听 `127.0.0.1:14328`, 直接提供 `frontend/dist` 的静态文件.

## 运行

需要 Rust 和 Node.js/npm. 连接实体钢琴还需要系统 MIDI 支持; Linux 使用 ALSA, 构建时可能需要 `libasound2-dev` 和 `pkg-config`, 运行账号需要 MIDI 设备访问权限.

```sh
npm --prefix frontend install
npm --prefix frontend run build
cargo run --release
```

打开 `http://127.0.0.1:14328/`. 没有连接钢琴时服务仍可启动, 多个浏览器之间仍可同步网页按键和踏板.

部署时先构建前端, 再构建并运行 Rust 程序:

```sh
npm --prefix frontend run build
cargo build --release
./target/release/piano-self
```

停止服务使用 `Ctrl+C` 或 `SIGTERM`. 服务关闭网页连接, 释放本程序发出的音符和踏板, 清灯并等待 MIDI 模块确认停止.

## 前端开发

先在一个终端运行 `cargo run`, 再在另一个终端运行:

```sh
npm --prefix frontend run dev
```

使用 Vite 输出的地址. 开发配置中的 `/api` 和 `/ws` 代理转发到 `http://127.0.0.1:14328`, 避免开发端口跨域. 部署使用 `npm --prefix frontend run build` 生成 `frontend/dist`, 不需要单独部署前端服务器.

## MIDI 设备

`PIANO_PORT` 是可选环境变量, 使用 MIDI 端口名称的子串匹配, 匹配忽略 ASCII 字母大小写, 未设置或为空时默认 `The ONE`. 未找到匹配端口时继续运行网页服务并等待设备出现.

```sh
PIANO_PORT="The ONE" cargo run --release
```

`connected` 表示双向 MIDI 端口可用, `lights` 表示厂商灯光握手就绪. 普通演奏输入不以灯光握手成功为前提.

- 网页动作才向琴发送演奏消息, 实体按键和踏板不会回送为演奏输出.
- 实体按键和踏板分别按 MIDI 通道记录, 任意通道按下即视为按下, 所有通道抬起才释放. 不把通道解释为音色层.
- 设备断开后清除所有物理状态, 保留网页持有状态; 重新连接后补发网页动作. 灯光可用后同步当前灯色.
- 网页亮红灯, 实体亮蓝灯. 同键同时按下时蓝灯优先, 实体松开后仍被网页持有时恢复红灯.
- 实体输入只覆盖标准 88 键 MIDI 音高 `21..108`. 延音踏板 CC64 为 `sustain`, CC66 为 `sostenuto`, CC67 为 `soft`, 数值大于等于 `64` 表示踩下.
- 单键灯消息使用 `0xA2 (note - 21) color`, 颜色 `0` 灭, `1` 红, `2` 蓝, 不发送未确认的混色.

厂商握手和设备细节见 [The ONE USB MIDI 协议](TheONE-USB-MIDI-Protocol.md).

## 乐谱回放

所有网页连接共享一个乐谱和回放进度. 最后一个 WebSocket 断开时停止回放并清理回放持有的键和踏板, 保留当前乐谱为就绪状态.

将 `.piano.json` 文件原文作为 `application/json` 请求体, 发送到 `POST /api/playback`. 请求上限为 4 MiB, 与 WebSocket 使用相同的同源校验.

```json
{"title":"示例","durationMs":2000}
```

校验成功返回上述结构的 HTTP 200, 原子停止旧回放并替换为新乐谱, 不自动开始播放. 格式或字段错误返回 HTTP 400 和 `{"error":"错误说明"}`, 不会替换当前乐谱. 跨源返回 HTTP 403 纯文本, 超出请求上限返回 HTTP 413 纯文本, 服务已停止返回 HTTP 503 和 `error`.

通过 WebSocket 控制同一回放:

```json
{"type":"playback","action":"play"}
```

`action` 可为 `play`, `pause`, `resume`, `stop`, `seek`, `speed` 或 `loop`. `status` 为 `empty`, `ready`, `playing`, `paused` 或 `finished`. 回放格式及调度规则见 [docs/playback.md](docs/playback.md).

回放按键保留文件中的力度, 网页按下力度为 `1..127`, 省略时为 `80`, 松开为 `0`. 同键多来源按严格并集持有, 实时首次按下使用该来源力度, 最后释放才发送 NoteOff. 重连时回放与手动同时按住同一键, 优先使用回放力度. 每个回放变化依次同步到 MIDI, 无其他持有者的相邻音符会先释放再按下.

## HTTP 和 WebSocket

`GET /api/state` 返回当前完整状态. 地址为 `http://127.0.0.1:14328/api/state`. HTTP 读取不会持有任何按键或踏板.

`WS /ws` 使用 JSON. 地址为 `ws://127.0.0.1:14328/ws`.

网页按下或松开琴键:

```json
{"type":"key","note":60,"down":true,"velocity":80}
{"type":"key","note":60,"down":false}
```

网页踩下或抬起踏板, `pedal` 只能为 `soft`, `sostenuto` 或 `sustain`:

```json
{"type":"pedal","pedal":"sustain","down":true}
{"type":"pedal","pedal":"soft","down":false}
```

连接首帧及每次状态变化均发送完整状态, HTTP 使用同一结构:

```json
{
  "type": "state",
  "connected": true,
  "lights": true,
  "keys": [
    {"note": 60, "source": "physical", "velocity": 110},
    {"note": 64, "source": "web", "velocity": 80}
  ],
  "pedals": [
    {"pedal": "sustain", "source": "web"}
  ],
  "playback": {
    "title": "示例",
    "status": "playing",
    "positionMs": 250,
    "durationMs": 2000,
    "speedPercent": 100,
    "loopRange": null
  }
}
```

`keys` 和 `pedals` 只包含按下项, `source` 为 `web` 或 `physical`. 未知消息, 无效 JSON 和超出 88 键范围的音高会被忽略.

每个 WebSocket 连接独立持有自己按下的键和踏板, 服务端合并各连接的网页状态. 连接断开或心跳超时时只清理该连接持有的状态. 慢连接不会阻塞其他连接, 未发送的旧状态会由最新完整状态替代. 服务每 15 秒发送 WebSocket Ping, 45 秒未收到客户端帧时关闭连接, 单次发送最多等待 5 秒. 浏览器 WebSocket 的 Origin 必须与 Host 同源, 跨源连接返回 403; 未发送 Origin 的原生客户端可连接.

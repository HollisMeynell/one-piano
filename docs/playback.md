# 回放文件与播放规范

## 范围

本功能播放自定义 JSON 区间事件, 不读取乐谱, 不转换歌曲, 不识别 MIDI 文件. 文档示例是自行设计的孤立音符与踏板练习.

文件扩展名建议为 `.piano.json`, 内容为 UTF-8 编码的 JSON. 上传接口处理原始请求体, 模块内部不读取文件, 不访问设备, 不创建客户端.

## 文件格式

根对象必须具有以下字段, 不接受未知字段或重复字段:

| 字段 | 类型与约束 |
| --- | --- |
| `version` | 整数 `1`, 必填 |
| `title` | 字符串, 必填, Unicode 字符数为 1 至 120, 纯空白字符串不合法, 首尾空白原样保留 |
| `durationMs` | 整数, 必填, 1 至 7200000, 单位为毫秒 |
| `events` | 非空数组, 必填, 最多 50000 个区间 |

根 JSON 原文不得超过 4194304 字节, 即 4 MiB. 上述数量约束作用于整个文件, 而不是单个事件类型. 时间和力度字段必须为 JSON 整数, 不接受字符串, 小数, 布尔值或 `null`.

按键事件示例形状:

```json
{"type":"key","note":60,"velocity":80,"startMs":0,"endMs":500}
```

踏板事件示例形状:

```json
{"type":"pedal","pedal":"sustain","startMs":0,"endMs":600}
```

| 事件字段 | 类型与约束 |
| --- | --- |
| `type` | 必填, 只能为 `key` 或 `pedal` |
| `note` | 仅按键事件可用, 必填, 整数 21 至 108, 对应 88 键钢琴范围, 中央 C 为 60 |
| `velocity` | 仅按键事件可用, 必填, 整数 1 至 127, 踏板事件不得包含此字段 |
| `pedal` | 仅踏板事件可用, 必填, `soft` 为柔音踏板, `sostenuto` 为选择性延音踏板, `sustain` 为延音踏板 |
| `startMs` | 必填, 非负整数, 单位为毫秒 |
| `endMs` | 必填, 正整数, 单位为毫秒 |

每个事件表示半开区间 `[startMs, endMs)`, 必须满足 `0 <= startMs < endMs <= durationMs`. 在 `startMs` 按下, 在 `endMs` 释放, 恰好到 `endMs` 时不再持有. 同按键音高或同踏板不得有重叠区间, 但相邻区间合法. 按键与踏板以及不同音高, 不同踏板之间可以重叠.

每个区间按下一次, 释放一次. 排序相同时, 先释放再按下. 因此同目标的相邻区间在前一区间释放后才按下新区间. 同一文件中的事件可以任意排列, 模块按时间与释放优先规则排序. JSON 原文不允许在对象后附加非空白字符.

## 示例

以下练习彼此独立, 不构成歌曲:

```json
{
  "version": 1,
  "title": "孤立音符与三种踏板练习",
  "durationMs": 5000,
  "events": [
    {"type":"key","note":60,"velocity":72,"startMs":0,"endMs":500},
    {"type":"key","note":64,"velocity":96,"startMs":1500,"endMs":2000},
    {"type":"key","note":67,"velocity":112,"startMs":3000,"endMs":3500},
    {"type":"pedal","pedal":"soft","startMs":0,"endMs":600},
    {"type":"pedal","pedal":"sostenuto","startMs":1400,"endMs":2100},
    {"type":"pedal","pedal":"sustain","startMs":2900,"endMs":3600}
  ]
}
```

## HTTP 与 WebSocket

`POST /api/playback` 接收原始 JSON 请求体, 建议使用 `Content-Type: application/json`. 校验成功返回 HTTP 200:

```json
{"title":"孤立音符与三种踏板练习","durationMs":5000}
```

非法原文返回 HTTP 400 与 `{"error":"..."}`, 且不替换现有乐谱. 原文超过服务请求体限制时返回 HTTP 413 纯文本, 服务状态服务已停止时返回 HTTP 503 与 `{"error":"..."}`. 上传成功会替换全局唯一的当前乐谱, 释放旧回放持有项, 回到 `ready`, 位置为 0, 不自动播放.

WebSocket 播放指令为:

```json
{"type":"playback","action":"play"}
```

`action` 使用小写. 播放状态位于 `type: state` 消息的 `playback` 对象中, 不是独立的 `type: playback` 消息. 状态消息示例为:

```json
{"type":"state","connected":false,"lights":false,"keys":[],"pedals":[],"playback":{"title":"孤立音符与三种踏板练习","status":"ready","positionMs":0,"durationMs":5000,"speedPercent":100,"loopRange":null}}
```

其中 `type`, `connected`, `lights`, `keys` 和 `pedals` 是完整状态消息的字段. 以下字段均位于 `playback` 对象中:

| 状态字段 | 含义 |
| --- | --- |
| `title` | 当前乐谱标题, 没有乐谱时为空字符串 |
| `status` | `empty`, `ready`, `playing`, `paused` 或 `finished` |
| `positionMs` | 当前位置, 非负整数, 不超过 `durationMs`, 单位为毫秒 |
| `durationMs` | 当前乐谱长度, 没有乐谱时为 0 |
| `speedPercent` | 速度百分比, 导入后为 100 |
| `loopRange` | 循环区间 `{startMs, endMs}`, 未启用时为 `null` |

## 播放与暂停语义

| 操作或事件 | 结果 |
| --- | --- |
| 初始状态 | `empty`, 标题为空, 位置和长度为 0 |
| 有效导入 | 替换全局一首乐谱, 释放旧回放持有项, 状态为 `ready`, 位置为 0 |
| `play` | 就绪时从当前位置开始, 其他状态从循环起点或曲首重播 |
| `seek` | 传 `positionMs` 跳转, 播放时恢复目标位置的按键和踏板, 暂停时保持静音. 跳出循环区间会取消循环 |
| `speed` | 传整数 `speedPercent` (25 至 200), 不改变当前乐谱位置 |
| `loop` | 传 `range` 对象设置起止毫秒 `startMs` 和 `endMs`, 至少间隔 100ms, 立即定位到起点并在半开区间内循环. 传 `null` 或停止播放可取消 |
| `pause` | 播放中先处理到当前时间已经到期的事件, 保存仍持有项, 释放回放持有项, 保留当前位置, 状态为 `paused` |
| `resume` | 在暂停位置恢复当时仍持有项, 按键使用原力度, 踏板使用原状态, 继续剩余时长, 不延长原 `endMs` |
| `stop` | 释放回放持有项, 位置归 0, 有乐谱时状态为 `ready`, 无乐谱时仍为 `empty` |
| 自然结束 | 到达 `durationMs`, 释放回放持有项, 位置为 `durationMs`, 状态为 `finished` |

`pause` 保存的是当前时刻有效的半开区间. 恰在 `endMs` 暂停时不恢复该区间, 恰在 `startMs` 暂停时恢复该区间. 非当前状态可执行的控制为无副作用操作, 例如暂停时 `pause`, 播放时 `resume`, 没有乐谱时 `play`.

全部网页共享同一首乐谱. 最后一个网页连接离开时, 服务必须执行 `stop`, 释放回放持有项, 保留已导入的乐谱并回到位置 0 的 `ready` 状态. 本模块不统计网页连接, 此行为由服务实现.

## 时间与输出规则

导入前完成全部校验, 非法文件不会影响当前播放器. 回放模块只产生按键和踏板变化, 不依赖设备. 服务先推进到当前时间, 再处理控制指令或发布状态. 读取状态快照本身不推进事件或释放持有项, 但到达文件长度时可显示 `finished`. 服务必须推进播放器并消费待发送变化, 不能仅凭快照判断设备已经释放.

`deadline` 在播放中返回最早的事件边界, 自然结束时间或下一次进度时点, 进度间隔为 250 毫秒. 其他状态返回 `None`. 服务以该绝对截止时间等待, 收到其他消息时重新计算, 不轮询空转. 事件时点由播放锚点和位置偏移计算, 不对每次等待或回调累计加时.

`Change::Key` 按下与暂停恢复携带文件原始 `velocity`, 松开时 `down` 为 `false`, `velocity` 为 0. 回放实际按下及 MIDI 设备重连恢复使用文件力度, 不统一改为手动输入力度. 手动网页输入按下力度为 1 至 127, 默认 80, 松开为 0. `Change::Pedal` 只表示踏板按下或释放, 具体 MIDI 控制值由设备层处理.

`take_changes` 按发生顺序取出并清空待发送变化. 服务以虚拟客户端 0 保存回放持有状态, 与手动网页输入合并为网页来源并合并 MIDI 输出持有. 物理输入只参与界面和灯光状态合并, 不回送演奏. 回放释放只移除虚拟客户端 0 的持有项, 不清除实体或手动网页持有状态.

网页手动输入与回放可以同时持有同一按键, MIDI 输出采用持有项的严格并集. 首次按下使用该来源的力度, 后续持有不重复按下, 最后一个持有项释放后才发送 NoteOff. 手动网页先持有时, 回放按下不覆盖首次力度. MIDI 设备重连时, 若回放仍持有该按键, 优先恢复其文件力度, 否则恢复现有网页持有项的力度.

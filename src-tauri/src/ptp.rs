// Precision Touchpad 触点组帧 + 三指手势状态机（纯逻辑，无平台依赖）
//
// 1) FrameAssembler：把 HID 输入报告组装成"一帧完整触点"。
//    - 并行模式：一份报告就含本帧全部触点（Contact Count = 本报告触点条目数）。
//    - 混合模式：一帧被拆成多份报告（首包带 Contact Count=N，后续包 Contact Count=0），
//      按 Scan Time 相同 + 序号累加组装；Contact Count 含 Tip=0 的抬指条目，
//      但只有 Tip=1 的触点进入帧数据。
// 2) Engine：三指状态机 —— 三指按住移动 → 左键拖拽（LeftDown/Move/LeftUp）；
//    三指快速轻点（位移小于阈值、时长 < 320ms）→ 复制（Ctrl+C）。
//
// 该文件可独立用 `rustc --test ptp.rs` 跑单测（不依赖 windows crate）。

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub enum Action {
    LeftDown,
    LeftUp,
    Move(i32, i32),
    Copy,
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub drag: bool,
    pub copy: bool,
}

/// 一条触点条目（来自 HID 报告；x/y 已换算成整数化的归一坐标）
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub id: u8,
    pub tip: bool,
    pub x: i32,
    pub y: i32,
}

/// 组帧结果
#[derive(Debug, PartialEq)]
pub enum Assembled {
    /// 一帧完整触点（仅含 Tip=1 的手指；空帧=全部抬起）
    Frame(Vec<(i32, i32)>),
    /// 仍在等同一帧的后续报告
    Pending,
    /// 报告异常（乱序/超时/id 重复）：丢弃本帧并复位
    Invalid,
}

const MAX_CONTACT_RECORDS: usize = 16;
const MAX_PACKET_DELAY_MS: u64 = 50;

#[derive(Default)]
pub struct FrameAssembler {
    expected: usize,
    received: usize,
    scan_time: Option<u32>,
    started: Option<Instant>,
    active: Vec<(i32, i32)>,
    ids: Vec<u8>,
}

impl FrameAssembler {
    pub fn reset(&mut self) {
        self.expected = 0;
        self.received = 0;
        self.scan_time = None;
        self.started = None;
        self.active.clear();
        self.ids.clear();
    }

    pub fn remaining(&self) -> usize {
        self.expected.saturating_sub(self.received)
    }

    /// 当前帧已累计收到的触点条目数（给无 Contact ID 的设备生成帧内唯一合成 id）
    pub fn received(&self) -> usize {
        self.received
    }

    /// 喂入一份报告解析出的触点条目。
    /// `count`: 报告里的 Contact Count（None = 旧式并行描述符没有该字段）。
    pub fn push(
        &mut self,
        count: Option<u32>,
        scan: Option<u32>,
        contacts: &[Contact],
        now: Instant,
    ) -> Assembled {
        // 没有 Contact Count 的旧并行设备：直接成帧（无组帧状态）
        let Some(count) = count else {
            self.reset();
            let pts = contacts.iter().filter(|c| c.tip).map(|c| (c.x, c.y)).collect();
            return Assembled::Frame(pts);
        };
        if count as usize > MAX_CONTACT_RECORDS {
            self.reset();
            return Assembled::Invalid;
        }
        if self.remaining() != 0 {
            // 混合模式后续包：Contact Count 为 0，必须与首包同一 Scan Time 且不超时
            let same_scan = scan.is_none() || self.scan_time.is_none() || scan == self.scan_time;
            let fresh = self
                .started
                .map(|t| now.duration_since(t) <= Duration::from_millis(MAX_PACKET_DELAY_MS))
                .unwrap_or(false);
            if count != 0 || !same_scan || !fresh {
                self.reset();
                return Assembled::Invalid;
            }
        } else {
            self.reset();
            self.expected = count as usize;
            self.scan_time = scan;
            self.started = Some(now);
        }
        if self.expected == 0 {
            self.reset();
            return Assembled::Frame(Vec::new());
        }
        let used = self.remaining().min(contacts.len());
        if used == 0 {
            self.reset();
            return Assembled::Invalid;
        }
        for c in contacts.iter().take(used) {
            if self.ids.contains(&c.id) {
                self.reset();
                return Assembled::Invalid;
            }
            self.ids.push(c.id);
            if c.tip {
                self.active.push((c.x, c.y));
            }
            self.received += 1;
        }
        if self.remaining() != 0 {
            return Assembled::Pending;
        }
        let pts = std::mem::take(&mut self.active);
        self.reset();
        Assembled::Frame(pts)
    }
}

const DRAG_START_PX: f64 = 4.0; // 三指位移超过该像素才按下左键（防抖动误拖）
const TAP_MAX_PX: f64 = 6.0; // 轻点允许的最大位移
const TAP_MAX_MS: u64 = 320; // 轻点最长按下时长
const STALE_MS: u64 = 1500; // 报告中断超过该时长 → 强制结束（防左键卡住）

#[derive(Default)]
pub struct Engine {
    session: bool,  // 正在跟踪一次三指手势
    dragging: bool, // 已发出 LeftDown（左键处于按住态）
    over: bool,     // 本次触摸超过 3 指 → 忽略直到全部抬起
    down_at: Option<Instant>,
    moved: f64,
    last: (f64, f64),
    acc: (f64, f64),
    last_report: Option<Instant>,
}

impl Engine {
    /// 喂入一帧触点（仅 tip=1 的触点，坐标已归一化到 0..SCALE）。
    /// `gx/gy`：每归一单位对应的屏幕像素位移（含手感增益）。
    pub fn feed(
        &mut self,
        pts: &[(i32, i32)],
        gx: f64,
        gy: f64,
        p: Params,
        now: Instant,
        act: &mut dyn FnMut(Action),
    ) {
        self.last_report = Some(now);
        let n = pts.len();
        if n == 0 {
            self.over = false;
            if self.session {
                self.finish(Tap::Yes, p, now, act);
            }
            return;
        }
        if n > 3 {
            // 4 指及以上：取消本次手势，直到全部抬起前不再触发
            self.over = true;
            if self.session {
                self.finish(Tap::No, p, now, act);
            }
            return;
        }
        if n < 3 {
            // 三指中有一指先抬起（或中途只剩两指）→ 结束本次手势
            if self.session {
                self.finish(Tap::Yes, p, now, act);
            }
            return;
        }
        // n == 3
        if self.over {
            return;
        }
        let cx = (pts[0].0 + pts[1].0 + pts[2].0) as f64 / 3.0;
        let cy = (pts[0].1 + pts[1].1 + pts[2].1) as f64 / 3.0;
        if !self.session {
            self.session = true;
            self.dragging = false;
            self.moved = 0.0;
            self.down_at = Some(now);
            self.last = (cx, cy);
            self.acc = (0.0, 0.0);
            return;
        }
        let dxs = (cx - self.last.0) * gx;
        let dys = (cy - self.last.1) * gy;
        self.last = (cx, cy);
        if !self.dragging {
            self.moved += (dxs * dxs + dys * dys).sqrt();
            if self.moved >= DRAG_START_PX && p.drag {
                self.dragging = true;
                act(Action::LeftDown);
                self.acc = (dxs, dys);
                self.pump(act);
            }
            return;
        }
        self.acc.0 += dxs;
        self.acc.1 += dys;
        self.pump(act);
    }

    fn pump(&mut self, act: &mut dyn FnMut(Action)) {
        let mx = self.acc.0.trunc() as i32;
        let my = self.acc.1.trunc() as i32;
        if mx != 0 || my != 0 {
            self.acc.0 -= mx as f64;
            self.acc.1 -= my as f64;
            act(Action::Move(mx, my));
        }
    }

    /// 异常帧/设备移除：中止当前手势（释放左键，但不当作轻点触发复制）
    pub fn cancel(&mut self, act: &mut dyn FnMut(Action)) {
        if self.dragging {
            self.dragging = false;
            act(Action::LeftUp);
        }
        self.session = false;
        self.over = false;
        self.down_at = None;
        self.moved = 0.0;
        self.acc = (0.0, 0.0);
    }

    /// 看门狗：报告断流（手指抬起包丢失）/ 开关被关闭时强制收尾，避免左键卡住
    pub fn tick(&mut self, p: Params, now: Instant, act: &mut dyn FnMut(Action)) {
        if !self.session {
            return;
        }
        let stale = self
            .last_report
            .map(|t| now.duration_since(t) >= Duration::from_millis(STALE_MS))
            .unwrap_or(false);
        let disabled = (!p.drag && !p.copy) || (self.dragging && !p.drag);
        if stale || disabled {
            self.over = false;
            self.finish(Tap::No, p, now, act);
        }
    }

    fn finish(&mut self, tap: Tap, p: Params, now: Instant, act: &mut dyn FnMut(Action)) {
        if self.dragging {
            self.dragging = false;
            act(Action::LeftUp);
        } else if matches!(tap, Tap::Yes) && p.copy && self.moved < TAP_MAX_PX {
            if let Some(t0) = self.down_at {
                if now.duration_since(t0) <= Duration::from_millis(TAP_MAX_MS) {
                    act(Action::Copy);
                }
            }
        }
        self.session = false;
        self.down_at = None;
        self.moved = 0.0;
        self.acc = (0.0, 0.0);
    }
}

#[derive(Clone, Copy)]
enum Tap {
    Yes,
    No,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pts(n: usize, x0: i32) -> Vec<(i32, i32)> {
        (0..n).map(|i| (x0 + i as i32 * 100, 200)).collect()
    }

    fn fd(e: &mut Engine, p: &[(i32, i32)], pms: Params, t: Instant, acts: &mut Vec<Action>) {
        e.feed(p, 1.0, 1.0, pms, t, &mut |a| acts.push(a));
    }

    #[test]
    fn engine_drag_and_tap() {
        let p = Params { drag: true, copy: true };
        let mut acts: Vec<Action> = Vec::new();
        let mut e = Engine::default();
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        // 三指按下
        fd(&mut e, &pts(3, 100), p, ms(0), &mut acts);
        // 移动 1 帧 3px（未过阈值）
        fd(&mut e, &pts(3, 103), p, ms(10), &mut acts);
        assert!(!acts.iter().any(|a| matches!(a, Action::LeftDown)));
        // 继续移动 → 过阈值 → LeftDown + Move
        fd(&mut e, &pts(3, 106), p, ms(20), &mut acts);
        fd(&mut e, &pts(3, 120), p, ms(30), &mut acts);
        assert!(acts.iter().any(|a| matches!(a, Action::LeftDown)), "acts={acts:?}");
        // 抬手 → LeftUp
        fd(&mut e, &[], p, ms(40), &mut acts);
        assert!(matches!(acts.last(), Some(Action::LeftUp)), "acts={acts:?}");
        // 轻点：三指按下 150ms 后抬手 → Copy，且不产生左键事件
        acts.clear();
        fd(&mut e, &pts(3, 100), p, ms(1000), &mut acts);
        fd(&mut e, &[], p, ms(1150), &mut acts);
        assert_eq!(acts.len(), 1, "acts={acts:?}");
        assert!(matches!(acts[0], Action::Copy));
        // 看门狗：拖拽中断流 → LeftUp
        acts.clear();
        fd(&mut e, &pts(3, 100), p, ms(2000), &mut acts);
        fd(&mut e, &pts(3, 120), p, ms(2010), &mut acts);
        fd(&mut e, &pts(3, 140), p, ms(2020), &mut acts);
        assert!(acts.iter().any(|a| matches!(a, Action::LeftDown)));
        e.tick(p, ms(4000), &mut |a| acts.push(a));
        assert!(matches!(acts.last(), Some(Action::LeftUp)), "acts={acts:?}");
    }

    #[test]
    fn engine_cancel_no_copy() {
        let p = Params { drag: true, copy: true };
        let mut acts = Vec::new();
        let mut e = Engine::default();
        let t0 = Instant::now();
        fd(&mut e, &pts(3, 100), p, t0, &mut acts);
        e.cancel(&mut |a| acts.push(a));
        assert!(acts.is_empty(), "cancel must not copy: {acts:?}");
        // 取消后可重新开始
        fd(&mut e, &pts(3, 100), p, t0 + Duration::from_millis(10), &mut acts);
        fd(&mut e, &pts(3, 120), p, t0 + Duration::from_millis(20), &mut acts);
        assert!(acts.iter().any(|a| matches!(a, Action::LeftDown)));
    }

    fn c(id: u8, tip: bool, x: i32, y: i32) -> Contact {
        Contact { id, tip, x, y }
    }

    #[test]
    fn assembler_parallel_frame() {
        let mut a = FrameAssembler::default();
        let t = Instant::now();
        let r = a.push(Some(3), Some(1), &[c(0, true, 10, 20), c(1, true, 30, 40), c(2, false, 0, 0)], t);
        assert_eq!(r, Assembled::Frame(vec![(10, 20), (30, 40)]));
        // 空帧（全部抬起）
        assert_eq!(a.push(Some(0), Some(2), &[], t), Assembled::Frame(Vec::new()));
    }

    #[test]
    fn assembler_hybrid_reports() {
        let mut a = FrameAssembler::default();
        let t = Instant::now();
        // 一帧三指，拆成 3 份报告：首包 count=3 scan=7，后续包 count=0 同 scan
        let r = a.push(Some(3), Some(7), &[c(1, true, 10, 20)], t);
        assert_eq!(r, Assembled::Pending);
        let t2 = t + Duration::from_millis(2);
        let r = a.push(Some(0), Some(7), &[c(2, true, 30, 40)], t2);
        assert_eq!(r, Assembled::Pending);
        let t3 = t + Duration::from_millis(4);
        let r = a.push(Some(0), Some(7), &[c(3, true, 50, 60)], t3);
        assert_eq!(r, Assembled::Frame(vec![(10, 20), (30, 40), (50, 60)]));
        // 混合帧里某指抬起（Tip=0 仍占 count）
        let r = a.push(Some(3), Some(8), &[c(1, false, 10, 20)], t3);
        assert_eq!(r, Assembled::Pending);
        let r = a.push(Some(0), Some(8), &[c(2, true, 31, 41), c(3, true, 51, 61)], t3);
        assert_eq!(r, Assembled::Frame(vec![(31, 41), (51, 61)]));
    }

    #[test]
    fn assembler_rejects_bad_packets() {
        let mut a = FrameAssembler::default();
        let t = Instant::now();
        // scan time 不一致 → Invalid 并复位
        assert_eq!(a.push(Some(2), Some(1), &[c(1, true, 1, 1)], t), Assembled::Pending);
        assert_eq!(
            a.push(Some(0), Some(2), &[c(2, true, 2, 2)], t + Duration::from_millis(1)),
            Assembled::Invalid
        );
        // 超时 → Invalid
        assert_eq!(a.push(Some(2), Some(3), &[c(1, true, 1, 1)], t), Assembled::Pending);
        assert_eq!(
            a.push(Some(0), Some(3), &[c(2, true, 2, 2)], t + Duration::from_millis(80)),
            Assembled::Invalid
        );
        // id 重复 → Invalid
        assert_eq!(
            a.push(Some(3), Some(4), &[c(1, true, 1, 1)], t),
            Assembled::Pending
        );
        assert_eq!(
            a.push(Some(0), Some(4), &[c(1, true, 2, 2)], t + Duration::from_millis(2)),
            Assembled::Invalid
        );
        // 复位后可继续正常组帧
        assert_eq!(
            a.push(Some(1), Some(9), &[c(4, true, 5, 6)], t),
            Assembled::Frame(vec![(5, 6)])
        );
    }
}

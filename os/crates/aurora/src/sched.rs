//! Preemptive priority scheduler with round-robin inside each priority level.
//!
//! Priority 0 is the highest. A higher-priority ready process preempts the
//! running one at the next tick; equal priorities share the CPU in time slices
//! of `quantum` ticks.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    Running,
    Blocked,
}

impl State {
    pub fn as_str(&self) -> &'static str {
        match self {
            State::Ready => "READY",
            State::Running => "RUN",
            State::Blocked => "BLOCK",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    pub priority: u8,
    pub state: State,
    pub cpu_ticks: u64,
    /// Remaining CPU ticks until the process exits; `None` = a service that never exits.
    pub burst: Option<u64>,
    pub frames: Vec<usize>,
}

pub struct Scheduler {
    pub procs: Vec<Process>,
    pub current: Option<u32>,
    pub quantum: u32,
    slice_left: u32,
    pub ticks: u64,
    pub context_switches: u64,
    next_pid: u32,
    last_pid: u32,
}

impl Scheduler {
    pub fn new(quantum: u32) -> Self {
        Scheduler {
            procs: Vec::new(),
            current: None,
            quantum: quantum.max(1),
            slice_left: 0,
            ticks: 0,
            context_switches: 0,
            next_pid: 1,
            last_pid: 0,
        }
    }

    pub fn spawn(
        &mut self,
        name: &str,
        priority: u8,
        burst: Option<u64>,
        frames: Vec<usize>,
    ) -> u32 {
        let pid = self.next_pid;
        self.next_pid += 1;
        self.procs.push(Process {
            pid,
            name: name.to_string(),
            priority: priority.min(7),
            state: State::Ready,
            cpu_ticks: 0,
            burst,
            frames,
        });
        pid
    }

    pub fn get(&self, pid: u32) -> Option<&Process> {
        self.procs.iter().find(|p| p.pid == pid)
    }

    /// Remove a process and return it (the caller releases its frames).
    pub fn kill(&mut self, pid: u32) -> Option<Process> {
        let idx = self.procs.iter().position(|p| p.pid == pid)?;
        if self.current == Some(pid) {
            self.current = None;
            self.slice_left = 0;
        }
        Some(self.procs.remove(idx))
    }

    pub fn block(&mut self, pid: u32) -> bool {
        match self.procs.iter_mut().find(|p| p.pid == pid) {
            Some(p) => {
                p.state = State::Blocked;
                if self.current == Some(pid) {
                    self.current = None;
                    self.slice_left = 0;
                }
                true
            }
            None => false,
        }
    }

    pub fn unblock(&mut self, pid: u32) -> bool {
        match self
            .procs
            .iter_mut()
            .find(|p| p.pid == pid && p.state == State::Blocked)
        {
            Some(p) => {
                p.state = State::Ready;
                true
            }
            None => false,
        }
    }

    fn pick(&self) -> Option<u32> {
        // lowest priority number first, then the next pid after `last_pid` (cyclic)
        self.procs
            .iter()
            .filter(|p| p.state != State::Blocked)
            .min_by_key(|p| {
                let dist = if p.pid > self.last_pid {
                    p.pid - self.last_pid
                } else {
                    p.pid + u32::MAX / 2 - self.last_pid
                };
                (p.priority, dist)
            })
            .map(|p| p.pid)
    }

    /// Advance the clock by one tick: dispatch (if needed), then charge the
    /// running process for this tick. Returns the process that exited, if any.
    /// The single-result API keeps this path allocation-free for IRQ callers.
    pub fn tick(&mut self) -> Option<Process> {
        self.ticks += 1;
        let preempt = match (self.current, self.pick()) {
            (Some(cur), Some(best)) => {
                let cp = self.get(cur).map(|p| p.priority).unwrap_or(7);
                let bp = self.get(best).map(|p| p.priority).unwrap_or(7);
                self.slice_left == 0 || bp < cp
            }
            (None, Some(_)) => true,
            _ => false,
        };
        if preempt {
            if let Some(cur) = self.current {
                if let Some(p) = self.procs.iter_mut().find(|p| p.pid == cur) {
                    if p.state == State::Running {
                        p.state = State::Ready;
                    }
                }
                self.last_pid = cur;
            }
            if let Some(next) = self.pick() {
                if let Some(p) = self.procs.iter_mut().find(|p| p.pid == next) {
                    p.state = State::Running;
                }
                if self.current != Some(next) {
                    self.context_switches += 1;
                }
                self.current = Some(next);
                self.slice_left = self.quantum;
            } else {
                self.current = None;
            }
        }
        let mut exited = None;
        if let Some(cur) = self.current {
            let mut done = false;
            if let Some(p) = self.procs.iter_mut().find(|p| p.pid == cur) {
                p.cpu_ticks += 1;
                if let Some(b) = p.burst.as_mut() {
                    *b = b.saturating_sub(1);
                    done = *b == 0;
                }
            }
            self.slice_left = self.slice_left.saturating_sub(1);
            if done {
                exited = self.kill(cur);
            }
        }
        exited
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Scheduler, n: usize) -> Vec<u32> {
        let mut order = Vec::new();
        for _ in 0..n {
            let _ = s.tick();
            order.push(s.current.unwrap_or(0));
        }
        order
    }

    #[test]
    fn round_robin_same_priority() {
        let mut s = Scheduler::new(2);
        let a = s.spawn("a", 3, None, vec![]);
        let b = s.spawn("b", 3, None, vec![]);
        let order = run(&mut s, 8);
        assert_eq!(order, [a, a, b, b, a, a, b, b]);
        assert_eq!(s.get(a).unwrap().cpu_ticks, 4);
        assert_eq!(s.get(b).unwrap().cpu_ticks, 4);
    }

    #[test]
    fn higher_priority_preempts() {
        let mut s = Scheduler::new(5);
        let low = s.spawn("low", 5, None, vec![]);
        run(&mut s, 2);
        assert_eq!(s.current, Some(low));
        let hi = s.spawn("hi", 1, None, vec![]);
        let _ = s.tick();
        assert_eq!(s.current, Some(hi));
        assert_eq!(s.get(low).unwrap().state, State::Ready);
    }

    #[test]
    fn processes_exit_after_burst() {
        let mut s = Scheduler::new(2);
        let a = s.spawn("short", 3, Some(3), vec![7, 8]);
        let mut exited = Vec::new();
        for _ in 0..10 {
            if let Some(process) = s.tick() {
                exited.push(process);
            }
        }
        assert_eq!(exited.len(), 1);
        assert_eq!(exited[0].pid, a);
        assert_eq!(exited[0].frames, [7, 8]);
        assert!(s.get(a).is_none());
        assert_eq!(s.current, None);
    }

    #[test]
    fn block_and_unblock() {
        let mut s = Scheduler::new(2);
        let a = s.spawn("a", 3, None, vec![]);
        let b = s.spawn("b", 3, None, vec![]);
        let _ = s.tick();
        assert_eq!(s.current, Some(a));
        assert!(s.block(a));
        let _ = s.tick();
        assert_eq!(s.current, Some(b));
        assert!(s.unblock(a));
        assert!(!s.unblock(b));
        assert!(!s.block(999));
    }

    #[test]
    fn kill_removes() {
        let mut s = Scheduler::new(2);
        let a = s.spawn("a", 3, None, vec![1]);
        let _ = s.tick();
        let p = s.kill(a).unwrap();
        assert_eq!(p.frames, [1]);
        assert_eq!(s.current, None);
        assert!(s.kill(a).is_none());
    }
}

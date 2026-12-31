#!/usr/bin/env python3
# Performance limits: first frame < 100 ms, 120 fps with 5,000 cards, agent change < 250 ms (T-01).
"""Measures the performance of the GUI on a seeded board.

Usage: scripts/perf.py <kartaro binary> <home folder> [--cards N] [--runs N] [--writes N] [--no-bench]

The binary needs the release build. The script prints:
- the time from the process start to the first frame on the screen, and the phases (`--timing`),
- the frame intervals and the CPU of a scroll of 3 s (`--bench-scroll`),
- the memory and the CPU of the idle GUI,
- the time from a write of another process to the reload of the GUI (`--bench-poll`).
"""
import argparse
import os
import re
import subprocess
import sys
import threading
import time


def now_us():
    return time.time_ns() // 1000


class Gui:
    """The GUI process and a thread that reads its stderr lines with their time."""

    def __init__(self, binary, home, flags):
        env = dict(os.environ, KARTARO_HOME=home)
        self.t0 = now_us()
        self.proc = subprocess.Popen([binary, "--timing", *flags], env=env, stdout=subprocess.DEVNULL,
                                     stderr=subprocess.PIPE, text=True, bufsize=1)
        self.lines = []
        self.lock = threading.Lock()
        self.thread = threading.Thread(target=self.read, daemon=True)
        self.thread.start()

    def read(self):
        for line in self.proc.stderr:
            with self.lock:
                self.lines.append((now_us(), line.rstrip()))

    def wait_for(self, pattern, timeout):
        """Returns (time, line) of the first line that matches `pattern`, or (None, None) after `timeout` s."""
        deadline = time.time() + timeout
        while time.time() < deadline:
            with self.lock:
                for t, line in self.lines:
                    if re.search(pattern, line):
                        return t, line
            if self.proc.poll() is not None:
                break
            time.sleep(0.01)
        return None, None

    def count(self, pattern):
        with self.lock:
            return sum(1 for _, line in self.lines if re.search(pattern, line))

    def wait_count(self, pattern, count, timeout):
        """Waits until `count` lines match `pattern`. Returns (time, line) of the last line, or (None, None)."""
        deadline = time.time() + timeout
        while time.time() < deadline:
            with self.lock:
                found = [(t, line) for t, line in self.lines if re.search(pattern, line)]
            if len(found) >= count:
                return found[-1]
            time.sleep(0.01)
        return None, None

    def print_lines(self, pattern, exclude=None):
        """Prints the lines that match `pattern` and do not match `exclude`."""
        with self.lock:
            for _, line in self.lines:
                if "kartaro: " in line and re.search(pattern, line) and not (exclude and re.search(exclude, line)):
                    print("  " + line)

    def stop(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.proc.kill()


def percentile(values, p):
    values = sorted(values)
    if not values:
        return 0.0
    k = int(round((len(values) - 1) * p))
    return values[min(k, len(values) - 1)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("home")
    ap.add_argument("--cards", type=int, default=5000)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--writes", type=int, default=10)
    ap.add_argument("--no-bench", help="the binary has no --bench-scroll and --bench-poll", action="store_true")
    ap.add_argument("--seed-only", action="store_true")
    args = ap.parse_args()
    binary = os.path.abspath(args.binary)
    home = os.path.abspath(args.home)

    if os.path.exists(home):
        sys.exit(f"{home} exists; give a folder that does not exist")
    env = dict(os.environ, KARTARO_HOME=home)
    t = now_us()
    subprocess.run([binary, "dev", "seed", str(args.cards)], env=env, check=True, stdout=subprocess.DEVNULL)
    print(f"seed {args.cards} cards: {(now_us() - t) / 1000:.0f} ms")
    if args.seed_only:
        return

    flags = [] if args.no_bench else ["--bench-scroll", "--bench-poll"]
    first_frames = []
    for run in range(args.runs):
        gui = Gui(binary, home, flags)
        try:
            t, line = gui.wait_for(r"first frame drawn after", 30)
            if t is None:
                print("no first frame line", file=sys.stderr)
                gui.print_lines(".")
                sys.exit(1)
            internal = int(re.search(r"drawn after (\d+)", line).group(1))
            first_frames.append(internal)
            print(f"run {run + 1}: first frame drawn after {internal} ms (process start to line: {(t - gui.t0) / 1000:.0f} ms)")
            gui.print_lines(r"after \d+ ms")

            # Scroll bench: 3 s after the first frame. The CPU samples run in that time.
            if not args.no_bench:
                top = subprocess.run(["top", "-l", "3", "-s", "1", "-pid", str(gui.proc.pid), "-stats", "pid,cpu,mem"],
                                     capture_output=True, text=True).stdout
                print(f"  scroll: cpu {top.strip().splitlines()[-1].split()[1]}%")
                gui.wait_for(r"scroll bench", 10)

            # Idle memory and CPU.
            time.sleep(2)
            rss = subprocess.run(["ps", "-o", "rss=", "-p", str(gui.proc.pid)], capture_output=True, text=True).stdout.strip()
            top = subprocess.run(["top", "-l", "3", "-s", "1", "-pid", str(gui.proc.pid), "-stats", "pid,cpu,mem"],
                                 capture_output=True, text=True).stdout
            cpu = top.strip().splitlines()[-1].split()[1]
            print(f"  idle: rss {int(rss) / 1024:.0f} MB, cpu {cpu}%")

            # Latency: each write of the CLI must show on the GUI.
            latencies = []
            reloads = []
            seen_count = gui.count(r"change seen")
            if not args.no_bench and args.writes:
                for i in range(args.writes):
                    subprocess.run([binary, "add", f"perf write {run}.{i}", "-p", "seed", "--status", "backlog"],
                                   env=env, check=True, stdout=subprocess.DEVNULL)
                    written = now_us()
                    _, seen = gui.wait_count(r"change seen", seen_count + 1, 5)
                    if seen is None:
                        print("  no change line", file=sys.stderr)
                        break
                    seen_count += 1
                    done, line = gui.wait_count(r"reload \d+\.?\d* ms", len(reloads) + 1, 5)
                    if done is None:
                        print("  no reload line", file=sys.stderr)
                        break
                    latencies.append((done - written) / 1000)
                    reloads.append(float(re.search(r"reload (\d+\.?\d*) ms", line).group(1)))
                    time.sleep(0.3)
                if latencies:
                    print(f"  latency: avg {sum(latencies) / len(latencies):.0f} ms, p95 {percentile(latencies, 0.95):.0f} ms, "
                          f"max {max(latencies):.0f} ms ({len(latencies)} writes); reload avg {sum(reloads) / len(reloads):.1f} ms, "
                          f"max {max(reloads):.1f} ms")
            gui.print_lines(r"first frame drawn|kartaro: reload |scroll bench")
        finally:
            gui.stop()

    print(f"first frame drawn: min {min(first_frames)} ms, avg {sum(first_frames) / len(first_frames):.0f} ms, "
          f"max {max(first_frames)} ms")


if __name__ == "__main__":
    main()

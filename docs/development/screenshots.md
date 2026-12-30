# Screenshots and performance runs

Index: [development.md](../development.md).

## Screenshots

On Linux, the screenshots need an X server: X11, or XWayland in a Wayland session (T-18). `make docs-shots` also needs ImageMagick there.

Use screenshots to check the GUI and to update the docs. Agents can read the PNG files.

```sh
make shot                          # PNG of the GUI with the data in KHOME → screenshots/kartaro.png
make shot OPEN=api#1 OUT=/tmp/a.png  # open a task dialog first
make shot ACTIVITY=1 OUT=/tmp/a.png # open the activity panel first
make docs-shots                    # sample data → docs/images/<name>-{light,dark}.png, 33 names
make docs-shots ONLY=team-board    # only team-board-light.png and team-board-dark.png
make docs-shots ONLY="board task-dark"  # board in the two themes, task only in the dark theme
```

The names are `board`, `switcher` (the project switcher), `task`, `code`, `settings`, `waiting`, `review` (the list To review), `group` (swimlanes by priority), `filter` (the
filter chips), `select` (the selection bar), `quick-add`, `help` (the shortcuts), `guide` (Getting started), `my-tasks`, `palette`, `activity`
and `code-image` (an image of a code round large).

The names of the team are `team-board` (a project with plans and a workflow at work), `team` (the page Team), `team-member` (the page of a member), `agents` (the view Agents),
`workflow` (the page Workflow), `plan-goal` (the dialog of the goal), `plan` (the page of a draft), `plan-approval` (the budget dialog before approval), `plans` (the tab
Plans), `plan-progress` (the progress of a plan), `plan-timeline` (the chart of that plan), `plan-graph` (the graph of that plan), `plan-change` (the change proposal of an approved plan), `plan-change-request` (the dialog of the request), `plan-change-working` (the agent at work on a change), `plan-change-error` (a failed approval of a change), `plans-timeline` (the chart of all the plans), `costs` (the tab Costs), `schedules`, `schedules-month` (the
calendar), `team-task` (a card at work in the workflow) and `team-code` (the code panel with the notes of a reviewer).

The images of `docs/images` have a width of 1400 px. `scripts/docs-shots.sh` resamples them with `sips` after the capture:
the capture has 2800 px and up to 4.8 MB, too heavy for a page of GitHub. The capture of the quick-add window is
smaller (840 px), so the script does not resample it.

At its end, `make docs-shots` runs `scripts/landing-images.sh`: each `assets/img/<name>.webp` in `landingpage/index.html` is a WebP copy of
`docs/images/<name>.png` (T-24). `make landing-images` does only this step. It needs ImageMagick, also on macOS. To add a screenshot to the
page, write its name in `index.html`. The image for the shared links (`preview.png`) is not a screenshot of the app: make it by hand.

- The `screenshot` cargo feature (`crates/gui`, `crates/cli`) enables `gpui/test-support`, because `Window::render_to_image` is only in that feature. On Linux it also adds `x11rb`. Do not use it for releases.
- The first build with the feature compiles GPUI again (about 2 minutes). Cargo keeps both builds, so later builds are fast.
- `scripts/docs-shots.sh` holds the sample data of the project `api`. `scripts/docs-team-seed.py` makes the data of the team in the project `checkout`: the members, the plans, the runs of the workflow, the schedules, the conversations with their cost and a small git repository with two branches for the code rounds. Change them when the docs need other states.
- `screenshots/` is in `.gitignore`. `docs/images/` is not.

## Performance runs

```sh
make perf N=5000        # release build, 5,000 cards, time to the first frame
scripts/perf.py target/release/kartaro /tmp/kartaro-perf-new --runs 5 --writes 10
```

`scripts/perf.py` works only on macOS. It starts the GUI some times and prints: the time from the process start to the first frame on the screen, the frame intervals and the CPU of a scroll of 3 s, the memory and the CPU of the idle GUI, and the time from a write of another process to the reload of the GUI. The home folder must not exist: the script does not delete it. The first run after a build is slow. Read the other runs.

Targets (T-01): first frame < 100 ms, 120 fps with 5,000 cards, agent change visible < 250 ms, idle RAM < 60 MB.
See [pending.md](../pending.md) for the current numbers.

# CI, releases and packages

Index: [development.md](../development.md).

## CI (GitHub Actions)

`.github/workflows/check.yml` runs `make check` on each push and each pull request (T-09).
A second job runs `make deny` on Ubuntu (T-17).
The first job runs on `macos-15` and `ubuntu-24.04`, because the GUI has code for each system (T-14).
On Linux it first installs the libraries of GPUI with `apt-get`; the list is in the workflow.
It installs `beta` with the `rustfmt` and `clippy` components through the inputs of the action, because the action does not read `rust-toolchain.toml`.
It caches the build (`Swatinem/rust-cache`).
A local `make check` that passes passes in the CI too.
This workflow does not push, does not make a release and does not publish.

`.github/workflows/pages.yml` publishes `landingpage/` to GitHub Pages (`https://toninho09.github.io/kartaro/`) when the folder changes on `main` (T-21). A manual run on `main` publishes it again.

`rustfmt.toml`: `max_width = 120`, `use_small_heuristics = "Max"`.

## Tests on Windows

The job `windows` of the CI runs `make check` and gives a debug `kartaro.exe` as an artifact (A-28). To test the GUI from Linux, use the VM in [windows-vm.md](../windows-vm.md).

## Make a release

A push of a `v*` tag publishes the release. Do these steps for each version:

1. On the branch of the version, change `version` in `Cargo.toml`. `make build` then updates `Cargo.lock`. Run `make check` and commit the two files.
2. Push the branch and open a pull request to `main` with the title `Kartaro <version>`. Wait for the workflow `check`.
3. Test the build of the release on the branch. This run publishes nothing. It keeps its files as artifacts for 14 days:

   ```sh
   gh workflow run release.yml --ref <branch>
   gh run list --workflow release.yml -L 1
   ```

   This step is necessary when the branch changes `release.yml`, `packaging/`, `scripts/package-linux.sh`, `scripts/package-macos.sh`, the toolchain or the dependencies. For other changes it is optional, because the run of the tag does the same build and publishes only when all the builds pass.
4. Merge the pull request. If `landingpage/` changed, the merge also publishes the page, so do the next step immediately.
5. Put the tag on the commit of the merge. The tag must agree with the version in `Cargo.toml`, else the build fails:

   ```sh
   git switch main && git pull
   git tag -a v<version> -m "Kartaro <version>"
   git push origin v<version>
   ```

6. When the run ends, look at the files in [Releases](https://github.com/toninho09/kartaro/releases): macOS (the archive, `Kartaro.app` in the `.zip` file and `kartaro.rb`), Linux, the AppImage, the `.zip` and the installer of Windows, the `.sha256` files and the `PKGBUILD`.
7. Update Homebrew (T-28): in `toninho09/homebrew-tap`, open a pull request that copies `kartaro.rb` of the release to `Casks/kartaro.rb`. The file has the new `version` and `sha256`. The first time, also delete `Formula/kartaro.rb`.

## Linux packages

`scripts/package-linux.sh <binary> <out>` makes the archive, the AppImage and the `PKGBUILD` (T-15). `release.yml` runs it after the release build. It needs `mksquashfs` (package `squashfs-tools`) and downloads the AppImage runtime. To publish in the AUR: copy the `PKGBUILD` of the GitHub Release to the AUR repository `kartaro-bin`, run `makepkg --printsrcinfo > .SRCINFO`, then commit and push the two files.

## macOS app bundle and Homebrew cask

`scripts/package-macos.sh <binary> <out> [build-info]` makes the macOS files of a release (T-28): the archive, `Kartaro.app` in a `.zip` file, and the cask `kartaro.rb` from the template `packaging/homebrew/kartaro.rb`.
`release.yml` runs it after the release build.
The bundle has `packaging/macos/Info.plist` (bundle identifier `com.toninho09.kartaro`) and an icon that `sips` and `iconutil` make from `packaging/linux/kartaro.png`.
The binary keeps the ad hoc signature of the linker.
The app has no Apple signature, so the cask has a `postflight_steps` block that removes the quarantine flag.
Homebrew `main` refuses `postflight` (style rule `Cask/InstallSteps`).

To test the cask before a release, make a copy with `url "file:///tmp/kartaro-dist/<zip>"` in place of the `https` URL, put the copy in the `Casks/` folder of a tap, then run `brew style <tap>/kartaro`, `brew audit --cask --strict <tap>/kartaro` and `brew install --cask <tap>/kartaro`. `brew audit` alone does not run the style rules of a tap. Homebrew 7 refuses a cask given by a path.

## Windows installer

`packaging/windows/kartaro.iss` is the script of the installer (T-22). `release.yml` compiles it with the Inno Setup 6 of the runner, then installs, runs and removes Kartaro. `kartaro.ico` comes from `packaging/linux/kartaro.png`. To test a change on Linux, install Inno Setup in a new Wine prefix and run `ISCC.exe` with the options at the top of the script.

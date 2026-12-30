cask "kartaro" do
  version "@VERSION@"
  sha256 "@SHA256@"

  url "https://github.com/toninho09/kartaro/releases/download/v#{version}/kartaro-#{version}-aarch64-apple-darwin.zip"
  name "Kartaro"
  desc "Native kanban board shared by humans and AI agents, with MCP"
  homepage "https://github.com/toninho09/kartaro"

  # The release has a binary for macOS arm64 only.
  # decisions (T-16)
  depends_on arch: :arm64
  depends_on :macos

  # The app goes to /Applications. The command `kartaro` is a link to the binary in the app.
  app "Kartaro.app"
  binary "Kartaro.app/Contents/MacOS/kartaro"

  # The app has no Apple signature (T-28). macOS marks the download with the quarantine flag, and
  # macOS stops a quarantined app that has no Apple signature: `kartaro --version` dies with
  # `Killed: 9`. Remove the flag after each install and upgrade. `xattr -dr` is a no-op when the
  # flag is not present.
  postflight_steps do
    run "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "{{appdir}}/Kartaro.app"]
  end
end

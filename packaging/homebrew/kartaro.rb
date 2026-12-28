cask "kartaro" do
  desc "Native kanban board shared by humans and AI agents, with MCP"
  homepage "https://github.com/toninho09/kartaro"
  version "@VERSION@"
  sha256 "@SHA256@"

  # The app has no Apple signature (T-28). See the `postflight` block.
  url "https://github.com/toninho09/kartaro/releases/download/v#{version}/kartaro-#{version}-aarch64-apple-darwin.zip"
  name "Kartaro"

  # The release has a binary for macOS arm64 only.
  depends_on arch: :arm64

  # The app goes to /Applications. The command `kartaro` is a link to the binary in the app.
  app "Kartaro.app"
  binary "Kartaro.app/Contents/MacOS/kartaro"

  # macOS marks the download with the quarantine flag. macOS stops a quarantined app that has no
  # Apple signature: `kartaro --version` dies with `Killed: 9`. Remove the flag after each install
  # and upgrade. `xattr -dr` is a no-op when the flag is not present.
  postflight do
    system_command "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "#{appdir}/Kartaro.app"]
  end
end

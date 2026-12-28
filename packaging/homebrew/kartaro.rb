cask "kartaro" do
  desc "Native kanban board shared by humans and AI agents, with MCP"
  homepage "https://github.com/toninho09/kartaro"
  version "@VERSION@"
  sha256 "@SHA256@"

  # The app has no Apple signature (T-28). Install with `--no-quarantine` to skip the Gatekeeper
  # block on the first start.
  url "https://github.com/toninho09/kartaro/releases/download/v#{version}/kartaro-#{version}-aarch64-apple-darwin.zip"
  name "Kartaro"

  # The release has a binary for macOS arm64 only.
  depends_on arch: :arm64

  # The app goes to /Applications. The command `kartaro` is a link to the binary in the app.
  app "Kartaro.app"
  binary "Kartaro.app/Contents/MacOS/kartaro"
end

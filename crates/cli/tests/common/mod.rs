//! Shell functions for the fake agents that talk to `kartaro mcp`.

/// `reply <id> <file>` waits until `file` has the reply with this ID, for some seconds at most.
/// The server stops when its input ends, so the agent must not close the input before the reply.
pub const REPLY: &str = r#"
reply() {
  tries=0
  while [ $tries -lt 500 ] && ! grep -q "^{\"jsonrpc\":\"2.0\",\"id\":$1," "$2" 2> /dev/null; do
    sleep 0.02
    tries=$((tries + 1))
  done
}
"#;

/// `call <tool> <arguments>` starts a server, calls one tool and prints the replies. It needs `REPLY`.
#[allow(dead_code, reason = "sandbox_escape.rs has its own calls")]
pub const CALL: &str = r#"
call() {
  out=$(mktemp)
  { printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fake","version":"1"}}}' \
    '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
    "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"$1\",\"arguments\":$2}}"; reply 2 "$out"; } | "$KARTARO_BIN" mcp > "$out"
  cat "$out"
  rm -f "$out"
}
"#;

- The MCP server over HTTP: `planck-cli mcp --listen ADDR:PORT` speaks MCP's Streamable HTTP on `/mcp`, for a
  client that connects to a running server rather than starting one. It needs a token of at least 32 characters
  (visible ASCII) in `PLANCK_MCP_TOKEN` (sent as `Authorization: Bearer …`), listens only on this machine unless `--allow-remote` is
  given, refuses requests from web pages (`Origin`) and, on loopback, any `Host` that isn't this machine, and serves
  one client at a time (`initialize` starts a new session with an `Mcp-Session-Id`). Without `--listen`, nothing
  changes (docs/mcp.md).

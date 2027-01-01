// The fields that the Settings screen has, as src/config/fields.rs has them for a coordinator:
// a test there finds where the two differ.
export default [
  {
    "title": "Players and servers",
    "fields": [
      {"name": "max-players", "title": "Players to a server", "note": "The most each game server takes", "kind": "number", "effect": "new-servers", "guarded": false},
      {"name": "ready-server", "title": "Keep a server ready", "note": "The first player waits for none to start", "kind": "switch", "effect": "restart", "guarded": false},
      {"name": "keep-empty-servers", "title": "Keep empty servers", "note": "Servers go on running with nobody in them", "kind": "switch", "effect": "restart", "guarded": false},
      {"name": "chat", "title": "Chat", "note": "Whether players can write to each other", "kind": "switch", "effect": "restart", "guarded": false},
      {"name": "agent-timeout", "title": "Seconds to wait for a machine", "note": "A machine not heard from for this long is dropped, from 1 to 10", "kind": "number", "effect": "restart", "guarded": false}
    ]
  },
  {
    "title": "Logging in",
    "fields": [
      {"name": "login", "title": "Ways to log in", "note": "What players are offered. Keep at least one", "kind": "ways", "effect": "restart", "guarded": false},
      {"name": "google-client", "title": "Google client id", "note": "From the Google Cloud console", "kind": "text", "effect": "restart", "guarded": false},
      {"name": "google-client-secret", "title": "Google client secret", "note": "Never shown here. You can only replace it", "kind": "secret", "effect": "restart", "guarded": false},
      {"name": "google-web-client", "title": "Google web client id", "note": "For players in a browser and on Android", "kind": "text", "effect": "restart", "guarded": false}
    ]
  },
  {
    "title": "Address",
    "fields": [
      {"name": "listen", "title": "Listens on", "note": "Players join here. This panel has its own port, below", "kind": "text", "effect": "restart", "guarded": false},
      {"name": "page-origin", "title": "Browser page", "note": "Where players open the game in a browser", "kind": "list", "effect": "restart", "guarded": false},
      {"name": "allow-origin", "title": "Other pages allowed", "note": "Pages elsewhere that may let players join, with commas between", "kind": "list", "effect": "restart", "guarded": false},
      {"name": "plain-http", "title": "Behind a proxy", "note": "The proxy does HTTPS, and this server plain HTTP", "kind": "switch", "effect": "restart", "guarded": false},
      {"name": "no-quic-warning", "title": "Hide the QUIC warning", "note": "For a server behind a proxy that carries no UDP", "kind": "switch", "effect": "at-once", "guarded": false}
    ]
  },
  {
    "title": "This panel",
    "fields": [
      {"name": "admin-listen", "title": "Listens on", "note": "127.0.0.1 lets in this machine, a proxy on it, and an SSH tunnel to it", "kind": "text", "effect": "restart", "guarded": true},
      {"name": "admin-origin", "title": "Public address", "note": "Where a proxy serves this panel, as https://play.example.com", "kind": "text", "effect": "restart", "guarded": true}
    ]
  }
];

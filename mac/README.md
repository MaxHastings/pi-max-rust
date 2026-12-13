# Pi-Max Rust Alpha

Personal macOS 26 preview. Open a folder and save a direction. Build and
Maintain prepare read-only requests using only that direction and the immediate
entry names from Rust project inspection. Review the full prompt, destination
and model. Cancel discards it. Send makes one request. Responses are untrusted
text. The app has no command runner or project editing tools.

The last folder is stored in app preferences. Saved directions live under
~/Library/Application Support/Pi-Max Rust Alpha, keyed by canonical project
path. Replies stay in the current window until you change projects or quit.
Save changes to Direction before quitting.

Rust owns storage, discovery, the pending prompt, the authorization check and
HTTP. SwiftUI provides the native folder picker, window, consent sheet and
in-memory activity. The C bridge exchanges UTF-8 JSON. A send consumes the
pending preview and must match it exactly.

## Local packaging

Use a trusted PI_MAX_CHAT_URL ending in /chat/completions and PI_MAX_CHAT_MODEL
in the build environment. They are compiled into the app. Run
`mac/build.sh "/absolute/new/Pi-Max Rust Alpha.app"` with Xcode command line
tools, Rust and the locked dependencies cached. The script signs locally and
refuses existing destinations. This personal build reads STRATA_API_KEY from
the existing ~/.config/opencode/strata-remote/serve-web.sh as plain data at
send time. It never runs the script. The current personal endpoint uses HTTP,
so only use it on a trusted connection with non-sensitive project information.

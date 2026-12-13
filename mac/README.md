# Pi-Max Rust Alpha

Personal macOS 26 preview. Open a folder and save a direction. Build and
Maintain prepare read-only requests using only that direction and the immediate
entry names from Rust project inspection. Review the full prompt, destination
and model. Cancel discards it. Send makes one request. Responses are untrusted
text. The app has no command runner or project editing tools.

The conversation shows actual response progress and provisional answer text.
Scroll up to pause following, then use Jump to latest to catch up. You can type
during a run. Nothing is queued or sent automatically. Once a turn completes,
Review reply shows the original request, completed exchanges and your new
message. Cancel keeps your draft. Only Send continues. Failed or incomplete
answers do not enter the next prompt. A new Build or Maintain request starts
fresh with a new listing. Saving Direction ends the previous reply context.
The 16,000 UTF-16 unit prompt limit applies to the entire exchange. No history
is silently dropped to make a request fit.

The last folder is stored in app preferences. Saved directions live under
~/Library/Application Support/Pi-Max Rust Alpha, keyed by canonical project
path. Replies stay in the current window until you change projects or quit.
Save changes to Direction before quitting.

Rust owns storage, discovery, the pending prompt, the authorization check and
HTTP streaming and the active conversation context. SwiftUI provides the native folder picker, window, consent sheet and
the in-memory transcript. The C bridge exchanges UTF-8 JSON. A send consumes the
pending preview and must match it exactly.

## Local packaging

Use a trusted PI_MAX_CHAT_URL ending in /chat/completions and PI_MAX_CHAT_MODEL
in the build environment. PI_MAX_PROFILE_NAME optionally separates the local
directions folder for a test build. They are compiled into the app. Run
`mac/build.sh "/absolute/new/Pi-Max Rust Alpha.app"` with Xcode command line
tools, Rust and the locked dependencies cached. The script signs locally and
refuses existing destinations. This personal build reads STRATA_API_KEY from
the existing ~/.config/opencode/strata-remote/serve-web.sh as plain data at
send time. It never runs the script. The current personal endpoint uses HTTP,
so only use it on a trusted connection with non-sensitive project information.

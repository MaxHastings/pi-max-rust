//! Search the project for the approved task's phrase and read the hits in the
//! native window.
//!
//! Behind the `macos-review` feature (macOS only). One approval drives the whole
//! run: `review_draft_for_task_search` opens the editable draft window - seeded from
//! the project's saved approved task when there is one, so a revisited run starts
//! from the last phrase instead of an empty box - and only an explicit Start task
//! click returns an [`ApprovedTask`]. Cancel or Escape approves nothing, searches
//! nothing and writes nothing. That window's note says the approval writes nothing
//! by itself and points at the consent window below, so it does not claim "no file
//! changes" - this flow does save the task, and the save is named first. That approved task's text is prose, so the search needle is the quoted search
//! term inside it: the first quoted span in document order, innermost preferred,
//! so a term quoted inside an example command is found even when the command
//! itself is wrapped in backticks, and it wins over any quote in the prose even
//! when a directory quote like 'src/' appears earlier in the task. Only when no
//! code span holds a quoted term does the first quoted span in document order
//! apply, innermost preferred, and a span that is just a path - a directory like
//! "src/" names where to look, not what to search for - is skipped. The prose is
//! never searched verbatim: it spans lines and matches no source line, which is
//! why searching the whole task text found nothing. Nothing in the task is executed or followed. The term goes
//! through the read-only [`search_workspace_text`] against the project root - no
//! filename, no network - and [`review_search`] shows every hit in its own
//! read-only window as `<path relative to the project>:<line number>: <the source
//! line>`, or says the term was not found. A task holding no quoted term ends with
//! an error before anything is searched *or* saved, so a termless task can never
//! replace the task already on disk.
//!
//! Consent comes before either action. Once the term exists,
//! `review_task_search_consent` shows the exact search term and the exact task file -
//! resolved read-only by [`approved_task_file`], the very path [`save_approved_task`]
//! writes to - and says whether that save replaces the task already there. It names
//! the action by the window's own button title, Search and save, and says the term is
//! looked for as one literal phrase, punctuation included, not as alternatives.
//! Cancel, Escape and the window close keep the previously saved task, search nothing,
//! write nothing and end the run. A task saved while that window is open is kept: the
//! file is read again before the write, and a task that arrived meanwhile stops the run
//! before anything is searched or written. So the reviewer sees what will be searched
//! and what will be saved before either happens, and the write is never made for a
//! term that cannot be used.
//!
//! After the results window acknowledges the hits, the run continues into discovery
//! without a new phrase window: the acknowledged hits pass through
//! [`select_matches_for_excerpt`] - the selection fills the excerpt limit without
//! exceeding it, and the hits that did not fit are counted, never dropped silently -
//! and [`excerpt_from_matches`], which joins exactly the selected `path:line: text`
//! lines that fit. The send-consent window (`review_send_consent`) then names the exact
//! URL and model, the saved direction verbatim, the project root's entry names and every
//! hit line that would be sent, so the reviewer sees exactly which project information
//! would leave the machine. If that reply holds no `Task:` line it is a question,
//! not a proposal: `review_clarification` shows the reply verbatim in a read-only
//! panel above an editable answer box, `review_send_consent_with_answer` then names
//! the exact URL and model, the direction, the entry names, every hit line, the
//! model's question and the typed answer - the follow-up carries the question
//! again with the answer, so both are shown before the send - and only an explicit
//! Send runs `discover_from_snapshot` with a `FollowUp::answer(question, answer)`
//! over the same snapshot; Cancel in either
//! window sends no follow-up, the answer stays on this machine, and the receipt
//! says the first discovery request already happened earlier in the run. Only an explicit Send click runs one discovery turn over
//! that same snapshot through [`discover_from_snapshot`], which reads nothing from disk:
//! a direction saved or a root file added while the consent window was open is never
//! sent. The reply is then read in full in its own read-only proposal window
//! (`review_proposal`): the explanation and the `Task:` line verbatim in a
//! scrollable non-editable panel, with Cancel, Done, "Correct the proposal" and
//! "Ask for the exact change",
//! and its wording states that the proposal itself changed nothing and nothing was
//! executed - so the full recommendation is readable in this Mac session without
//! the terminal. "Correct the proposal" opens a correction box with the proposal
//! verbatim above the editable box, and a non-blank typed correction opens a fresh
//! send-consent window naming the URL, model, direction, hit lines, the proposal
//! being corrected and the typed correction, with the app-added exact-change shape
//! ask [`correction_ask_request`] appended after the reviewer's own words and
//! labelled as app-added so the consent keeps the two apart - only an explicit
//! Send there runs one follow-up turn over the same snapshot with `follow_up`, and the corrected reply
//! is read in the same proposal window even when no `Task:` line parsed, shown as
//! `Task: none` with the explanation verbatim, so the actual before and after stay
//! readable without retyping the goal or naming source lines; Cancel in either
//! window ends the run, and an earlier clarification, if there was one, is kept:
//! a correction of a proposal that already answered a question carries that question
//! and the answer already given in the follow-up, so the consent window names them
//! verbatim and the request does not lose them. "Ask for the exact change" is the
//! no-typed continuation: the click opens no box and types nothing, and the
//! follow-up resends the same proposal verbatim over the same snapshot with the
//! fixed [`pi_max::review::PROPOSAL_ASK_REQUEST`] text asking the model for the
//! exact change, a fresh send-consent window names the proposal, that new text and
//! any preserved clarification verbatim before its explicit Send, and only that
//! Send runs the follow-up turn; Cancel there is final and its stop line names the
//! requests that already happened. Every follow-up - the answer, the correction and
//! the ask - takes the one [`send_follow_up`] path, so the consent window, the Send
//! line and the stop line are built once and name the same pieces: a correction is
//! reported as the proposal and the typed correction, never as a question and an
//! answer this run never gave, and an ask is never reported as a typed correction.
//! The task section never claims a
//! missing `Task:` line where one was there and only refused: a fenced reply whose
//! `Task:` line the rules rejected is shown as `Task: none accepted` with the rule
//! that refused it, and the resend and the consent name that same account.
//! Cancel, Escape and the window close there send nothing - no request is made - and
//! the run ends with success carrying the receipt for the save this run already made:
//! because the task was written earlier, no line after "Approved task saved." may say
//! nothing was written. The same receipt rides on the send's own result line, so the
//! send never reads as undoing the save. The endpoint comes from the
//! caller's environment: `PI_MAX_CHAT_URL`, `PI_MAX_CHAT_MODEL` and
//! `PI_MAX_CHAT_TOKEN`; the token is sent only to that URL and is never printed or
//! written anywhere. A run with no chat configuration is still a successful local-only
//! search: the term is searched read-only, the hits are shown, and then the run stops
//! before sending, naming which setting is missing and adding the receipt for the task it
//! already saved - it is not an error and does not exit with failure, so the earlier
//! local-only use keeps working. The reply is printed as a proposal, escaped so a reply
//! cannot reconfigure the terminal: the run proposes only, never edits the project, retains
//! no source and runs no commands. Nothing outside the two storage files is written:
//! after Start task, this example saves the approved task with [`save_approved_task`]
//! next to the project's direction file, so `<data_dir>/project-directions/` still holds
//! only the `*.json` direction and the `*.approved-task.json` task for this project - no
//! scratch file, no output file, no third artifact. The task text itself may be several
//! lines of prose: only the quoted term is searched, and a quoted span that is blank,
//! spans lines, or names only a path is skipped while the scan keeps looking.
//!
//! The quoted-line check window can then report a failed check back. When at least
//! one quoted line failed, `review_quoted_lines_with_report` shows the same window
//! with a third button, "Report the failed check": the click types nothing and
//! sends nothing, it returns the failed verdicts with their `path:line` locations
//! and none of the file's current text, and the follow-up still goes through the
//! one [`send_follow_up`] path - so a fresh send-consent window names the proposal,
//! that evidence and any preserved clarification before its explicit Send, and
//! cancelling there is final. The privacy limit is the point: the source this
//! re-check read stays local even when a check fails, and only the verdict and the
//! already disclosed location can leave.
//!
//! Run with:
//!
//! ```text
//! cargo run --offline --features chat,macos-review --example search_approved_task -- \
//!     <data_dir> <project_root>
//! ```
//!
//! Check the result: launch it with `PI_MAX_CHAT_URL`, `PI_MAX_CHAT_MODEL` and
//! `PI_MAX_CHAT_TOKEN` set, type a task whose search term sits in quotes - for example
//! search for "search_workspace_text" in src - into the draft window and click Start
//! task. The consent window then shows the exact term and the exact task file before
//! anything is searched or saved: check those two, click Search and save, and read the
//! matched lines and their `path:line` locations in the results window. Press Cancel
//! there instead and confirm the `*.approved-task.json` file still holds the previous
//! task. The send-consent window then names the exact URL and model, the direction,
//! the entry names and every hit line that would be sent: read it, click Send, and the
//! terminal shows the proposal built from exactly those hit lines; open it again and
//! press Cancel instead and confirm the line saying no request was made and nothing was
//! sent - and that it still names the task file this run already saved. If the reply
//! asks a question instead of proposing, the clarification window shows it verbatim
//! above the answer box: type an answer, press Review answer - it sends nothing,
//! it only opens the consent window - check that the consent window names the URL,
//! model, direction, the hit lines, the model's question and your typed answer,
//! then press Send and read the follow-up proposal; press Cancel in either window
//! and confirm the line saying the follow-up request was not made *and* that the
//! first discovery request already left this machine earlier in the run. If the
//! proposal is wrong instead of missing, press "Correct the proposal" in the
//! proposal window, type the correction, press Review correction - it sends
//! nothing, it only opens the consent window - check that the consent window names
//! the proposal being corrected and your typed correction verbatim alongside the
//! URL, model, direction and hit lines, then press Send and read the corrected
//! proposal in the window, even when its reply carries no `Task:` line; press
//! Cancel in either window and confirm the stop line names the request that
//! already happened *and* names the proposal and your typed correction as the
//! pieces that were not sent - not a question this run never answered. If the proposal needs more precision rather than a typed
//! correction, press "Ask for the exact change" in the proposal window - it opens
//! no box and types nothing - check that the consent window names the proposal
//! verbatim, the fixed ask text about the exact change and, when the run already
//! answered a question, that question and answer, then press Send and read the
//! follow-up proposal; press Cancel in either window and confirm the stop line
//! says the follow-up was not made and names the requests that already happened.
//! If a check fails instead - press the quoted-line window's "Report the failed
//! check" - confirm the evidence it carries names the failed `path:line` locations
//! and their verdicts and no current source text, check that the consent window
//! names the proposal, that evidence and the URL, model, direction and hit lines,
//! then press Send and read the corrected proposal; press Cancel in either window
//! and confirm no follow-up was made and the current text never left this machine.
//! Run the same flow with a reply whose quoted lines all match: the quoted-line
//! window then offers only Cancel and Done, because there is nothing failed to
//! report. Run the same
//! flow without `PI_MAX_CHAT_URL` set: the search and the results window still work, and
//! the run then stops before sending with success, naming the missing setting and the
//! saved task rather than failing. Leave the search
//! consent window open and save a task from another run: when you answer, the run stops
//! and that task is kept. Afterwards, list `<data_dir>/project-directions/`: it
//! contains only the direction file and the `*.approved-task.json` file. Use a
//! disposable data directory for testing.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pi_max::chat::complete;
use pi_max::proposal::{
    create_task, discover_from_snapshot, excerpt_from_matches, select_matches_for_excerpt,
    FollowUp, Intent, Proposal,
};
use pi_max::review::{
    proposal_verbatim, review_clarification, review_proposal, review_quoted_lines_with_report,
    review_send_consent, review_send_consent_with_answer, ProposalReview, QuotedCheckReview,
    PROPOSAL_ASK_REQUEST,
};
use pi_max::{
    approved_task_file, inspect_project, quoted_lines_named_by, read_approved_task,
    read_project_goal, review_consent_stale, review_draft_for_task_search, review_search,
    review_task_search_consent, save_approved_task, search_workspace_text, verify_quoted_lines,
    ProjectGoal, SearchMatch,
};

const CORRECTION_ASK_LABEL: &str = "[Added by the app after your correction, not typed by you:] ";

/// The lead [`PROPOSAL_ASK_REQUEST`] opens with: it says no correction was typed,
/// which would be false for a correction, so only the shape after it is reused.
const PROPOSAL_ASK_LEAD: &str =
    "The reviewer asked for the exact change without typing a correction. ";

fn exact_change_shape() -> &'static str {
    PROPOSAL_ASK_REQUEST
        .strip_prefix(PROPOSAL_ASK_LEAD)
        .unwrap_or(PROPOSAL_ASK_REQUEST)
}

fn correction_ask_request() -> String {
    format!("{CORRECTION_ASK_LABEL}{}", exact_change_shape())
}

fn correction_typed(typed: &str) -> String {
    format!("{typed}\n\n{}", correction_ask_request())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        return Err("usage: cargo run --offline --features chat,macos-review \
             --example search_approved_task -- <data_dir> <project_root>"
            .to_string());
    }
    let data_dir = PathBuf::from(&args[0]);
    let project = PathBuf::from(&args[1]);
    if !project.is_dir() {
        return Err(format!(
            "project root {} is not a directory (the project key is its canonical path)",
            project.display()
        ));
    }

    // Seed the window from the saved approved task so a revisited run starts
    // from the last phrase. The text stays private: only whether a seed exists
    // is reported, never the phrase itself.
    let saved = read_approved_task(&data_dir, &project)
        .map_err(|err| format!("could not read the saved approved task: {err}"))?;
    // The text as it stands now, so the consent window's claim about this file can be
    // checked again after the window closes.
    let described = saved.as_ref().map(|task| task.text().to_owned());
    let seed = described.clone().unwrap_or_default();
    if saved.is_some() {
        println!("Draft window seeded from the saved approved task.");
    } else {
        println!("No saved approved task; the draft window starts empty.");
    }

    // A blank editable draft: no inspection, no completion, nothing read from
    // the model. The caller supplies the text, which is only what the window
    // starts from.
    let mut draft = create_task();
    draft.edit_task(seed);

    // The native window blocks this main thread. Some(approved) comes only from
    // an explicit Start task click; Cancel and Escape yield None and nothing is
    // searched or written. The note says the approval writes nothing itself and
    // points at the consent window below, so it never claims "no file changes".
    let review = review_draft_for_task_search(draft);
    let approved = match review {
        Some(approved) => approved,
        None => {
            println!("Cancelled: nothing approved, nothing searched and nothing was written.");
            return Ok(());
        }
    };

    // The needle is chosen before anything is written: the quoted search term
    // inside the approved task text, not the whole prose, which spans lines and
    // matches no source line. Extracting it is pure text selection - nothing in the
    // task is executed. A task holding no quoted term ends here, so the saved task
    // is never replaced by a task that cannot be searched.
    let needle = match quoted_search_term(approved.text()) {
        Some(term) => term,
        None => {
            return Err(
                "the approved task holds no quoted search term, so nothing was \
                 searched and the previously saved task was kept; put the search \
                 term in quotes inside the task text and start again"
                    .to_string(),
            );
        }
    };

    // Consent before either action: the window names the exact term and the exact
    // task file, and whether the save replaces the task already there. Read-only
    // path resolution - naming the file creates nothing.
    let task_file = approved_task_file(&data_dir, &project)
        .map_err(|err| format!("could not work out the task file path: {err}"))?;
    if review_task_search_consent(&task_file, &needle, saved.is_some()).is_none() {
        println!(
            "Cancelled: nothing was searched and nothing was written; the previously \
             saved task was kept."
        );
        return Ok(());
    }

    // The consent window blocks the main thread, so another run or process can save a
    // task while the reviewer is deciding. The file is read again before the write:
    // if it no longer holds the task the window described, that newer task is kept,
    // nothing is searched and nothing is written.
    let now = read_approved_task(&data_dir, &project)
        .map_err(|err| format!("could not re-read the saved approved task: {err}"))?
        .map(|task| task.text().to_owned());
    if !task_file_still_as_described(described.as_deref(), now.as_deref()) {
        review_consent_stale(&task_file);
        println!(
            "Stopped: the approved task file changed while the consent window was open, so the \
             task saved meanwhile was kept and nothing was searched or written."
        );
        return Ok(());
    }

    // The one write of this run: the approved task file beside the direction
    // file, so the directions directory gains no other artifact.
    save_approved_task(&data_dir, &project, &approved)
        .map_err(|err| format!("could not save the approved task: {err}"))?;
    println!("Approved task saved.");
    // The receipt for that write, built once here and reused in every line below it, so
    // no later claim can deny a file this run already wrote.
    let saved_note = saved_note(&task_file, saved.is_some());

    // The search itself is read-only
    // against the project root, case-sensitive, with the skips the window states.
    let matches = search_workspace_text(&project, &needle)
        .map_err(|err| format!("could not search {}: {err}", project.display()))?;

    // Privacy: the phrase and the hits stay in the windows below; the terminal
    // carries no phrase and no location until the proposal itself.
    match review_search(&needle, &matches) {
        Some(()) => {}
        None => {
            println!(
                "Cancelled: results were not acknowledged, nothing was joined or sent. {saved_note}"
            );
            return Ok(());
        }
    }

    // The acknowledged hits are selected before any window or request: the
    // selection fills the excerpt limit without exceeding it, and the hits that
    // did not fit are counted, so none is dropped silently and no request can
    // carry hits that did not fit.
    let (selected, dropped) = select_matches_for_excerpt(&matches);
    if dropped > 0 {
        println!(
            "Selected {} of {} hit line(s); {dropped} hit line(s) did not fit under the \
             excerpt limit and are neither sent nor named as hits below.",
            selected.len(),
            matches.len()
        );
    } else {
        println!(
            "All {} hit line(s) fit under the excerpt limit.",
            matches.len()
        );
    }
    let excerpt = excerpt_from_matches(&selected).map_err(|err| err.to_string())?;
    println!(
        "Joined the selected hit line(s) into one excerpt ({} characters) for discovery.",
        excerpt.chars().count()
    );

    // The snapshot the consent window names and the request below carries come
    // from this one listing, taken before the window opens: the direction and the
    // entry names are the same values in both.
    let goal = read_project_goal(&data_dir, &project).map_err(|err| err.to_string())?;
    let entry_names = inspect_project(&project)
        .map_err(|err| format!("could not list the project root: {err}"))?;

    // The endpoint is the caller's: read it from the environment, never printed.
    // With no chat configuration the search above was still a valid local-only run, so
    // the run stops here *before the window opens* and ends with success: no request is
    // made, and the line names the missing setting and the save this run already made
    // instead of failing with an error.
    let config = match chat_config() {
        Ok(config) => config,
        Err(missing) => {
            println!("{}", send_stopped_note(&missing, &saved_note));
            return Ok(());
        }
    };
    // Borrowed, not moved: the config itself rides into the proposal window and
    // the correction branch, so the same endpoint serves the whole run.
    let ChatConfig { url, model, token } = &config;

    // The one send window: it names the exact URL and model, the saved direction
    // verbatim, the entry names, every hit line that will be sent and how many
    // hits did not fit and will not be sent. Only an explicit Send click
    // continues; Cancel, Escape and the window close send nothing.
    let entries: Vec<String> = entry_names
        .iter()
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    match review_send_consent(url, model, &goal.text, &entries, &selected, dropped) {
        Some(()) => {}
        None => {
            // Honest receipt: this click sends nothing, but the task written earlier in
            // this run is still on disk, so the line says what did not happen *and* what
            // already did.
            let line = send_stopped_note("Cancelled in the consent window", &saved_note);
            println!("{line}");
            return Ok(());
        }
    }
    println!("Send clicked: running one discovery turn with the listed hits as the excerpt.");

    // One discovery turn over the consented snapshot only: the direction read
    // before the window opened, those entry names and the joined selected hit
    // lines. Nothing is read from disk here, so a direction saved or a file added
    // while the window was open stays out of the request - the reviewer consented
    // to what the window named, and that is all that leaves the machine. The
    // reply comes back as a proposal only: nothing is executed, nothing is written.
    let proposal = discover_from_snapshot(
        &goal,
        &entry_names,
        Intent::Build,
        Some(&excerpt),
        None,
        |prompt| complete(url, model, token, prompt),
    )
    .map_err(|err| format!("{err}. {saved_note}"))?;

    // The clarification branch: the first reply holds no `Task:` line, so it is a
    // question rather than a proposal. Show it verbatim with an editable answer
    // box, consent to the follow-up, and continue the same turn over the same
    // snapshot - no disk read, no restart, no rewriting of the saved direction.
    // The consented snapshot rides along so a later correction of the follow-up
    // proposal goes over the same values, and the earlier clarification is kept.
    let snapshot = ConsentedSnapshot {
        project: &project,
        goal: &goal,
        entry_names: &entry_names,
        excerpt: &excerpt,
        selected: &selected,
        dropped,
    };
    if proposal.task().is_none() {
        return clarify_then_send(snapshot, proposal.explanation(), &config, &saved_note);
    }

    // The full recommendation is read in this Mac session, in the read-only
    // proposal window: Done acknowledges it and the run ends, Cancel acknowledges
    // nothing and ends the run, and "Correct the proposal" types a correction and
    // continues over the same snapshot without starting over. This path had no
    // question to answer, so there is no earlier clarification to carry.
    read_proposals(snapshot, proposal, &config, &saved_note, None)
}

/// The clarification branch: the first reply asked a question instead of proposing.
///
/// `question` is the reply verbatim - what the model asked; `config` carries the
/// endpoint the caller's environment supplies and `saved_note` the receipt for the
/// save this run already made. The clarification window
/// shows it unchanged above an editable answer box; Cancel, Escape and the window
/// close there end the run with the follow-up request unmade and the answer local.
/// The send-consent window then names the exact URL and model, the direction, the
/// entry names, every hit line, the model's question and the typed answer - the
/// follow-up resends the question with the answer, so both are shown - and only an
/// explicit Send continues the same discovery turn over the same snapshot with
/// `follow_up = Some((question, answer))`. Nothing is read from disk here, so the
/// consented values are exactly what leaves the machine. The follow-up and the
/// answer ride the one [`send_follow_up`] path the correction and ask continuations
/// use, so this branch cannot disclose or cancel differently from them.
fn clarify_then_send(
    snapshot: ConsentedSnapshot<'_>,
    question: &str,
    config: &ChatConfig,
    saved_note: &str,
) -> Result<(), String> {
    println!("The reply asked a question; opening the clarification window.");
    let answer = match review_clarification(question) {
        Some(answer) => answer,
        None => {
            // Honest receipt: no follow-up was made, the answer stayed local, but the
            // task this run saved earlier stands.
            let line = clarification_cancelled_note(saved_note);
            println!("{line}");
            return Ok(());
        }
    };
    // The exchange this run just had, kept so a later correction of the proposal it
    // produced carries the question and the answer already given instead of losing
    // them. Owned text, because the proposal it came from is moved on below.
    let clarified = Clarification {
        question: question.to_owned(),
        answer: answer.clone(),
    };

    // One path for every follow-up turn: the consent window names this follow-up,
    // the Send line and the stop line name the same pieces, and the request sends
    // exactly the value the reviewer approved.
    let proposal = match send_follow_up(
        snapshot,
        FollowUp::answer(question, answer.as_str()),
        "the model's question and the typed answer",
        config,
        saved_note,
    ) {
        Ok(Some(proposal)) => proposal,
        Ok(None) => return Ok(()),
        Err(message) => return Err(message),
    };
    // The follow-up reply is read in the same proposal window as the direct path,
    // including its correction branch: even when no `Task:` line parsed here, the
    // window shows the reply verbatim, and a correction goes over the same snapshot.
    // The clarification is kept - it was already sent with the answer, nothing here
    // re-asks it, and a later correction carries it again instead of dropping it.
    read_proposals(snapshot, proposal, config, saved_note, Some(&clarified))
}

/// Read the proposal in the window, and while "Correct the proposal" or "Ask for
/// the exact change" keeps being chosen, continue it over the same snapshot
/// without starting over.
///
/// Done acknowledges the reply and the run ends with the receipt; Cancel
/// acknowledges nothing and ends the run, keeping the earlier save. Both
/// continuations take the one [`send_follow_up`] path and differ only in the
/// follow-up they build: "Correct the proposal" carries the proposal verbatim the
/// correction box already showed together with the typed correction, and "Ask for
/// the exact change" carries that same proposal verbatim together with the fixed
/// ask text the click adds and nothing typed. `clarification` is the exchange this
/// run already had, when it had one: [`clarified_pair`] puts it on the follow-up and
/// [`continuation_pieces`] names it, so the consent window, the Send line and the
/// stop line all name the same pieces and neither continuation can describe the
/// pieces the other sends. The corrected or
/// asked reply is then read in the same window even when no `Task:` line was accepted -
/// the panel says which of the two happened, `Task: none` for a reply with no `Task:` line and
/// `Task: none accepted` for one whose visible line the rules refused - so the
/// actual before and after stay readable here without retyping the goal or naming
/// source lines, and each correction gets its own fresh consent. The reply is
/// printed in the terminal once, when the run resolves: a correction shows the next
/// proposal in the window instead of printing a second copy of it.
fn read_proposals(
    snapshot: ConsentedSnapshot<'_>,
    proposal: Proposal,
    config: &ChatConfig,
    saved_note: &str,
    clarification: Option<&Clarification>,
) -> Result<(), String> {
    let mut current = proposal;
    loop {
        // Re-check the quoted before-lines *this reply* named against the current
        // files, read-only under the existing search read ceiling, and report the
        // per-pair verdict in its own read-only window before the proposal is
        // shown. The pairs come from the reply's own text, never from the search
        // hits: the hits are locations, not quotes, so a reply that quoted nothing
        // is reported as quoting nothing rather than as hits that match. Only a
        // location the disclosed hits already named is read - the model's text never
        // authorizes a read beyond them - and a mismatch is reported as "does not
        // equal the quote", never as proof the file changed, while a still-matching
        // line is never presented as proof the proposed change works. Cancel, Escape
        // and the window close end the review here: the proposal is never shown.
        let named = quoted_lines_named_by(current.explanation());
        let checks = verify_quoted_lines(snapshot.project, &named, snapshot.selected);
        match review_quoted_lines_with_report(&checks) {
            Some(QuotedCheckReview::Acknowledged) => {}
            Some(QuotedCheckReview::ReportFailedCheck { evidence }) => {
                let report = format!(
                    "[Pi-Max local quote check]\n{evidence}\nCorrect the proposal using the disclosed \
                     excerpt. If a line changed or disappeared, explain what needs a fresh search \
                     without guessing its current text. For supported edits only, use this format. {}",
                    exact_change_shape()
                );
                let shown =
                    proposal_verbatim(current.explanation(), current.task(), current.task_line());
                current = match send_follow_up(
                    snapshot,
                    FollowUp {
                        earlier: &shown,
                        typed: &report,
                        clarification: clarified_pair(clarification),
                    },
                    &continuation_pieces(
                        "the local check report and request for a correction",
                        clarification,
                    ),
                    config,
                    saved_note,
                ) {
                    Ok(Some(proposal)) => proposal,
                    Ok(None) => return Ok(()),
                    Err(message) => return Err(message),
                };
                continue;
            }
            None => {
                println!("{}", quoted_check_cancelled_note(saved_note));
                return Ok(());
            }
        }

        match review_proposal(current.explanation(), current.task(), current.task_line()) {
            None => {
                println!("{}", proposal_cancelled_note(saved_note));
                return Ok(());
            }
            Some(ProposalReview::Acknowledged) => {
                print_proposal(&current);
                println!("{}", sent_note(saved_note));
                return Ok(());
            }
            Some(ProposalReview::Correction { typed, proposal }) => {
                // The verbatim the box showed is reused as the resend, so it is
                // assembled once and nothing is printed until the run resolves. The
                // exact-change shape ask rides on the typed field *after* the
                // reviewer's own words, labelled by its own text, so the consent
                // window keeps the reviewer's exact words and the app-added ask
                // distinguishable. The follow-up and the words naming its pieces are
                // built together from the preserved exchange, so the consent, the
                // Send line and the stop line name the same pieces.
                let typed_with_ask = correction_typed(&typed);
                current = match send_follow_up(
                    snapshot,
                    FollowUp::correcting(&proposal, &typed_with_ask, clarified_pair(clarification)),
                    &continuation_pieces(
                        "the typed correction and the app-added ask",
                        clarification,
                    ),
                    config,
                    saved_note,
                ) {
                    Ok(Some(proposal)) => proposal,
                    Ok(None) => return Ok(()),
                    Err(message) => return Err(message),
                };
            }
            Some(ProposalReview::Ask { proposal }) => {
                // The click typed nothing: the same verbatim is resent with the
                // fixed ask text, over the same snapshot, after fresh consent.
                current = match send_follow_up(
                    snapshot,
                    FollowUp {
                        earlier: &proposal,
                        typed: PROPOSAL_ASK_REQUEST,
                        clarification: clarified_pair(clarification),
                    },
                    &continuation_pieces(
                        "the ask text the click adds, nothing typed",
                        clarification,
                    ),
                    config,
                    saved_note,
                ) {
                    Ok(Some(proposal)) => proposal,
                    Ok(None) => return Ok(()),
                    Err(message) => return Err(message),
                };
            }
        }
    }
}

/// One follow-up turn over the consented snapshot: fresh consent, then the send.
///
/// This is the only path a follow-up takes, so the answer to a question, a
/// correction of a proposal and the no-typed ask cannot drift apart in what they
/// disclose, what stays on this machine, or what cancelling does. `follow_up` is one
/// value for both the consent window and the request, so what the reviewer approved
/// is exactly what is sent, and `pieces` - built by [`continuation_pieces`] for a
/// proposal continuation - names the same pieces in the Send line and in the stop
/// line. Nothing is read from disk here: the consented direction, entry names and
/// hit lines are exactly what leaves the machine, and nothing else is sent.
///
/// `Ok(None)` ends the run - cancelled in the consent window, with the receipt
/// naming the pieces that were not sent and the requests that already happened; that
/// cancel is final. `Ok(Some(proposal))` is the follow-up reply, parsed the same way
/// as every other turn: a reply with no accepted `Task:` line yields no task, and
/// nothing here weakens that or writes anything.
fn send_follow_up(
    snapshot: ConsentedSnapshot<'_>,
    follow_up: FollowUp<'_>,
    pieces: &str,
    config: &ChatConfig,
    saved_note: &str,
) -> Result<Option<Proposal>, String> {
    let ChatConfig { url, model, token } = config;
    let ConsentedSnapshot {
        project: _,
        goal,
        entry_names,
        excerpt,
        selected,
        dropped,
    } = snapshot;
    let entries: Vec<String> = entry_names
        .iter()
        .map(|name| name.to_string_lossy().into_owned())
        .collect();

    // Fresh informed consent: the window names the exact URL and model, the
    // direction, the entry names, every hit line, and every piece of the follow-up -
    // the model's earlier text, the reviewer's message and, when there was one, the
    // preserved clarification. Cancel, Escape and the window close send nothing.
    match review_send_consent_with_answer(
        url,
        model,
        &goal.text,
        &entries,
        selected,
        dropped,
        Some(follow_up),
    ) {
        Some(()) => {}
        None => {
            // Honest receipt: the follow-up is not sent, but the requests that
            // already happened in this run stand, so the line names them and names
            // the pieces this follow-up would have carried, and nothing else.
            let line =
                follow_up_stopped_note("Cancelled in the consent window", pieces, saved_note);
            println!("{line}");
            return Ok(None);
        }
    }
    println!("Send clicked: continuing the same discovery turn with {pieces}.");

    let proposal = discover_from_snapshot(
        goal,
        entry_names,
        Intent::Build,
        Some(excerpt),
        Some(follow_up),
        |prompt| complete(url, model, token, prompt),
    )
    .map_err(|err| format!("{err}. {saved_note}"))?;
    Ok(Some(proposal))
}

/// The preserved exchange as a follow-up carries it: `None` when this run never
/// answered a question, so no continuation can put a question or an answer on the
/// request that was never given.
fn clarified_pair(clarification: Option<&Clarification>) -> Option<(&str, &str)> {
    clarification.map(|c| (c.question.as_str(), c.answer.as_str()))
}

/// The pieces one proposal continuation carries, named once: the proposal verbatim
/// the window already showed, the reviewer's own message, and - when this run
/// already answered a question - the preserved question and answer.
///
/// Both continuations build their list here, from their own message and the
/// preserved exchange, and the same list is what the Send line and the stop line
/// name while the consent window names the follow-up those pieces come from. So a
/// correction is never reported as resending a question this run never answered, and
/// an ask is never reported as a typed correction. Pure formatting: nothing is read,
/// written or sent.
fn continuation_pieces(message: &str, clarification: Option<&Clarification>) -> String {
    if clarification.is_some() {
        format!("the proposal verbatim, {message}, and the earlier question and answer")
    } else {
        format!("the proposal verbatim and {message}")
    }
}

/// The exchange this run already answered: the model's question and the answer the
/// reviewer typed. Owned text, so it outlives the proposal that asked and the
/// proposal that answered it, and it can ride into a later correction. Pure data:
/// nothing is read, written or sent from it.
#[derive(Clone)]
struct Clarification {
    question: String,
    answer: String,
}

/// The consented snapshot: everything the send-consent window named and the
/// follow-up request carries - the direction, the entry names, the joined selected
/// hit lines and how many hits did not fit - held together so the clarification
/// branch takes one value. Pure data: nothing is read, written or sent from it.
#[derive(Clone, Copy)]
struct ConsentedSnapshot<'a> {
    project: &'a std::path::Path,
    goal: &'a ProjectGoal,
    entry_names: &'a [std::ffi::OsString],
    excerpt: &'a str,
    selected: &'a [SearchMatch],
    dropped: usize,
}

/// The line for a run cancelled in the clarification window: the follow-up request
/// was not made and the typed answer stayed on this machine, while the receipt says
/// the first discovery request already happened earlier in this run, carried the
/// direction, the entry names and the hit lines, and the receipt for the save this
/// run already made stands with it.
fn clarification_cancelled_note(saved_note: &str) -> String {
    format!(
        "Cancelled in the clarification window: the follow-up request was not made, so the typed \
         answer stayed on this machine. The first discovery request was already made earlier in \
         this run and already carried the direction, the entry names and the hit lines; nothing \
         after this point sends anything further. {saved_note}"
    )
}

/// The line for a run cancelled in the proposal window: the reply is only
/// acknowledged by an explicit Done click, so a cancel acknowledges nothing and
/// ends the run. The discovery turn already proposed - nothing was executed - and
/// the receipt for the save this run already made stands with it, so the line
/// never says the run wrote nothing.
fn proposal_cancelled_note(saved_note: &str) -> String {
    format!(
        "Cancelled in the proposal window: the proposal was not acknowledged, so nothing \
         beyond this point happened. Nothing was executed by this window. {saved_note}"
    )
}

/// The line for a run stopped before a follow-up request: `reason` names what
/// happened and `pieces` names, from the one follow-up value, exactly what that
/// request would have carried.
///
/// Every follow-up - the answer to a question, a correction of a proposal and the
/// no-typed ask - stops here, so the receipt can never describe pieces this run
/// never sent: a correction is reported as the proposal and the correction, never
/// as a question and an answer, and an ask is never reported as a typed correction.
/// Cancelling cannot claim nothing left the machine either: the requests that
/// already happened stand, and the cancel is final.
fn follow_up_stopped_note(reason: &str, pieces: &str, saved_note: &str) -> String {
    format!(
        "{reason}: the follow-up request was not made, so {pieces} were not sent again. The \
         first discovery request was already made earlier in this run and already carried the \
         direction, the entry names and the hit lines, and every request made after it stands; \
         nothing after this point sends anything further. {saved_note}"
    )
}

/// The line for a run whose review of the named quoted lines was cancelled: the
/// proposal was never shown, the re-check only read locations the disclosed search
/// results already named and changed nothing, and no further request is made here.
/// The receipt for the save this run already made stands with it, so the line never
/// says the run wrote nothing.
fn quoted_check_cancelled_note(saved_note: &str) -> String {
    format!(
        "Cancelled in the quoted-line review window: the proposal was not shown and no further \
         request was made. The re-check only read the locations the disclosed search results \
         already named, changed nothing and sent nothing. {saved_note}"
    )
}

/// The endpoint settings this run needs in order to send, read together so a missing
/// one is named before any window opens and no request is half-made.
fn chat_config() -> Result<ChatConfig, String> {
    Ok(ChatConfig {
        url: env("PI_MAX_CHAT_URL")?,
        model: env("PI_MAX_CHAT_MODEL")?,
        token: env("PI_MAX_CHAT_TOKEN")?,
    })
}

/// The three endpoint settings, kept apart from the environment reads: the token is
/// only ever passed on to [`complete`], and never printed.
struct ChatConfig {
    url: String,
    model: String,
    token: String,
}

/// What this run already wrote, stated once and reused in every later line.
///
/// The approved task file is written before the search and before any send window, so no
/// line after that save may say the run wrote nothing: the receipt names the exact file,
/// says whether the save replaced the task already there, and says the save stands
/// whatever the reviewer does next. Pure formatting - nothing is read or written here.
fn saved_note(task_file: &Path, replacing: bool) -> String {
    let replaced = if replacing {
        ", replacing the task that was already saved there"
    } else {
        ""
    };
    format!(
        "This run already saved the approved task at {resolved}{replaced}; that file holds the \
         approved text now, and nothing after this point undoes that save.",
        resolved = task_file.display(),
        replaced = replaced
    )
}

/// The line for a run that stopped before making the request, carrying the receipt for the
/// save it already made: `reason` names what happened - the missing setting or the
/// cancelled click - verbatim, and the hits, the direction and the entry names are all
/// named as having stayed on this machine.
fn send_stopped_note(reason: &str, saved_note: &str) -> String {
    format!(
        "{reason}: the request was not made, so no hit line, direction or entry name left this \
         machine. {saved_note}"
    )
}

/// The line after a completed discovery turn: the turn proposed only and wrote nothing,
/// and the receipt for the run's own earlier save stands with it.
fn sent_note(saved_note: &str) -> String {
    format!(
        "Proposal received: the discovery turn only proposed - nothing was executed, and no file \
         was written by it. {saved_note}"
    )
}

/// Print the proposal, escaping both strings: they are model output, so a reply
/// must not be able to reconfigure the terminal or hide what it said.
fn print_proposal(proposal: &Proposal) {
    println!(
        "Proposal explanation: {}",
        display_safe(proposal.explanation())
    );
    match proposal.task() {
        Some(task) => println!("Proposed task: {}", display_safe(task)),
        None => println!("Proposed task: none"),
    }
}

/// Render text for printing with every control character escaped as `\xNN`.
fn display_safe(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '\n' | '\t' => out.push(ch),
            _ if ch.is_control() => {
                let mut encoded = [0u8; 4];
                for byte in ch.encode_utf8(&mut encoded).as_bytes() {
                    out.push_str(&format!("\\x{byte:02x}"));
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set, so no request can be made"))
}

/// Whether the consent answer can still be acted on: the approved task file must
/// still hold the task the consent window described. Pure comparison of the two
/// texts the run read - nothing is read or written here.
fn task_file_still_as_described(described: Option<&str>, now: Option<&str>) -> bool {
    described == now
}

/// Pull the first quoted search term out of the approved task text.
///
/// The task text is prose describing the investigation; the term worth searching
/// for is the one quoted inside it, for example inside an example command. The
/// whole prose is never the needle, and neither is a bare directory: a quoted
/// term inside a backtick code span wins over every quote in the prose, so an
/// unedited proposal that quotes the search location ('src/') before the command
/// still yields the term quoted inside the command. Only when no code span holds
/// a quoted term does the first quoted span in document order apply, innermost
/// preferred, and a span that is just a path (a slash, no whitespace - "src/" or
/// "src/lib.rs") is skipped while the scan keeps looking. Recognized quote
/// styles: `"..."`, `` `...` `` and `'...'`; a span must be closed, non-blank and
/// single-line. An apostrophe inside a word ("don't") never opens a span: single
/// quotes only count when the opening quote starts a word and the closing one
/// ends it. Pure text selection: nothing is read, written, or executed.
fn quoted_search_term(task: &str) -> Option<String> {
    let chars: Vec<char> = task.chars().collect();
    let limit = chars.len();

    // Pass one: the term is quoted inside the example command, so a quoted span
    // inside a backtick code span wins over any quote in the prose, including a
    // directory quote like 'src/' that appears earlier in the task.
    let mut i = 0;
    while i < limit {
        if chars[i] != '`' {
            i += 1;
            continue;
        }
        let Some(offset) = chars[i + 1..limit].iter().position(|&c| c == '`') else {
            break; // no closing backtick: no span can close, so none follows
        };
        let j = i + 1 + offset;
        if let Some(inner) = first_innermost_span(&chars, i + 1, j, true) {
            return Some(inner.2);
        }
        i = j + 1;
    }

    // Pass two: no code span holds a quoted term. Fall back to the first quoted
    // span in document order, skipping spans that name only a path.
    first_innermost_span(&chars, 0, limit, false).map(|(_, _, text)| text)
}

/// True when `text` names a path rather than a search term: it holds a slash and
/// no whitespace, so it points at a location (`src/`, `src/lib.rs`) instead of
/// prose to find.
fn is_plain_path(text: &str) -> bool {
    text.contains('/') && !text.chars().any(char::is_whitespace)
}

/// The recognized quote style of `c`, as (open, close, word_bounds). Word bounds
/// mean the opening quote must start a word and the closing quote must end one,
/// which keeps an apostrophe inside prose out of the span rules.
fn quote_style(c: char) -> Option<(char, char, bool)> {
    match c {
        '"' => Some(('"', '"', false)),
        '`' => Some(('`', '`', false)),
        '\'' => Some(('\'', '\'', true)),
        _ => None,
    }
}

/// True when `chars[i]` is a quote that may open a span at a word start.
fn opens_a_word(chars: &[char], i: usize) -> bool {
    i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '('
}

/// True when `chars[j]` is a quote that may close a span at a word end.
fn closes_a_word(chars: &[char], j: usize) -> bool {
    j + 1 == chars.len() || chars[j + 1].is_whitespace() || chars[j + 1].is_ascii_punctuation()
}

/// The first innermost quoted span within `chars[from..limit]`, as
/// (open index, close index, trimmed text). Innermost means that when a span
/// wraps another quoted span, the nested one is returned instead, unless the
/// nested span names only a path and `allow_paths` is false. Blank spans and
/// spans that cross a newline are skipped - the search matches whole lines - and
/// the scan keeps looking after them.
fn first_innermost_span(
    chars: &[char],
    from: usize,
    limit: usize,
    allow_paths: bool,
) -> Option<(usize, usize, String)> {
    let mut i = from;
    while i < limit {
        let Some((_, close, word_bounds)) = quote_style(chars[i]) else {
            i += 1;
            continue;
        };
        if word_bounds && !opens_a_word(chars, i) {
            i += 1;
            continue;
        }
        let Some(offset) = chars[i + 1..limit].iter().position(|&c| c == close) else {
            i += 1;
            continue;
        };
        let j = i + 1 + offset;
        if word_bounds && !closes_a_word(chars, j) {
            i += 1;
            continue;
        }
        // A quoted span nested inside this one is the tighter term; take it,
        // unless it names only a path and paths are not allowed here.
        if let Some(inner) = first_innermost_span(chars, i + 1, j, allow_paths) {
            if allow_paths || !is_plain_path(&inner.2) {
                return Some(inner);
            }
        }
        let text: String = chars[i + 1..j].iter().collect();
        let trimmed = text.trim();
        if !trimmed.is_empty()
            && !trimmed.contains('\n')
            && (allow_paths || !is_plain_path(trimmed))
        {
            return Some((i, j, trimmed.to_string()));
        }
        i = j + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    // Only the wording checks name a task-line state, so it is imported here.
    use pi_max::proposal::TaskLine;

    /// The task the run would save, built the same way the window builds it.
    fn approved(text: &str) -> pi_max::ApprovedTask {
        let mut draft = create_task();
        draft.edit_task(text);
        draft.start_task().expect("a non-blank task approves")
    }

    /// The file did not move while the consent window was open, so the answer is
    /// still acted on.
    #[test]
    fn an_unchanged_task_file_is_still_acted_on() {
        assert!(task_file_still_as_described(Some("first"), Some("first")));
        assert!(task_file_still_as_described(None, None));
        assert!(!task_file_still_as_described(Some("first"), None));
        assert!(!task_file_still_as_described(None, Some("first")));
    }

    /// A task saved by another run while the consent window was open must survive:
    /// the re-read sees the move, so the run stops and nothing is overwritten.
    #[test]
    fn a_task_saved_while_the_window_was_open_survives() {
        let dir = tempfile::tempdir().expect("temp dir");
        let data_dir = dir.path().join("data");
        let project = dir.path();
        let first = "Search for \"first\" in src.";
        let newer = "Search for \"second\" in src.";

        // What the consent window described, before the window was opened.
        save_approved_task(&data_dir, project, &approved(first)).expect("save");
        let described: Option<String> = read_approved_task(&data_dir, project)
            .expect("read")
            .map(|task| task.text().to_owned());

        // Another run saves while the reviewer is deciding.
        save_approved_task(&data_dir, project, &approved(newer)).expect("save");
        let now: Option<String> = read_approved_task(&data_dir, project)
            .expect("read")
            .map(|task| task.text().to_owned());

        // The move is seen, so the write is skipped - and the check itself writes
        // nothing, so the newer task is what the file holds.
        assert!(!task_file_still_as_described(
            described.as_deref(),
            now.as_deref()
        ));
        let kept = read_approved_task(&data_dir, project)
            .expect("read")
            .map(|task| task.text().to_owned());
        assert_eq!(kept.as_deref(), Some(newer));

        // With no move, the same comparison lets the approved task be saved.
        assert!(task_file_still_as_described(now.as_deref(), now.as_deref()));
    }

    /// The reported failure: the unedited proposal quoted the directory 'src/'
    /// in its prose and the real term inside the example command; the window
    /// searched for 'src/' and matched unrelated fixtures instead.
    #[test]
    fn the_command_quote_wins_over_an_earlier_directory_quote() {
        let task = "Search for the prompt and choices in 'src/'. \
                    Example command: `rg -n \"prompt and choices\" src/`.";
        assert_eq!(
            quoted_search_term(task).as_deref(),
            Some("prompt and choices")
        );
    }

    #[test]
    fn code_span_wins_even_when_a_path_quote_follows() {
        let task = "Run `rg \"needle\" src` now; the directory \"src/\" is \
                    where to look.";
        assert_eq!(quoted_search_term(task).as_deref(), Some("needle"));
    }

    #[test]
    fn directory_quotes_alone_yield_no_term() {
        assert_eq!(
            quoted_search_term("Look in \"src/\" and in 'src/lib.rs'."),
            None
        );
    }

    #[test]
    fn prose_quote_is_used_when_no_code_span_holds_one() {
        assert_eq!(
            quoted_search_term("Find the prompt; the term is \"needle\" here.").as_deref(),
            Some("needle")
        );
    }

    #[test]
    fn innermost_term_inside_a_backticked_command() {
        assert_eq!(
            quoted_search_term("Run `grep -n \"search_workspace_text\" src`.").as_deref(),
            Some("search_workspace_text")
        );
    }

    #[test]
    fn apostrophes_inside_words_do_not_open_spans() {
        assert_eq!(
            quoted_search_term("Don't search for \"choices\" verbatim.").as_deref(),
            Some("choices")
        );
    }

    /// The reported problem: the run said "Approved task saved." and then said nothing
    /// was written after a cancelled send or after the reply. The receipt names the file
    /// the run already wrote, so neither line can deny that save.
    #[test]
    fn the_receipt_names_the_file_this_run_already_saved() {
        let task_file = std::path::Path::new("/tmp/data/project-directions/x.approved-task.json");

        let new_file = saved_note(task_file, false);
        assert!(new_file.contains("/tmp/data/project-directions/x.approved-task.json"));
        assert!(new_file.contains("already saved"));
        // A file with nothing there before is not described as having been replaced.
        assert!(!new_file.contains("replacing"));
        // The receipt never claims the run wrote nothing.
        assert!(!new_file.contains("nothing was written"));

        let replaced = saved_note(task_file, true);
        assert!(replaced.contains("replacing the task that was already saved there"));
        assert!(!replaced.contains("nothing was written"));
    }

    /// A cancelled send must say what did not happen *and* carry the receipt, so the line
    /// cannot read as undoing the save the run already made.
    #[test]
    fn a_cancelled_send_line_keeps_the_earlier_save() {
        let saved_note = saved_note(std::path::Path::new("/tmp/task.json"), true);
        let line = send_stopped_note("Cancelled in the consent window", &saved_note);

        assert!(line.starts_with("Cancelled in the consent window:"));
        assert!(line.contains("the request was not made"));
        assert!(line.contains(&saved_note));
        // No request was made, so the named project information stayed local.
        assert!(line.contains("no hit line, direction or entry name left this machine"));
        assert!(!line.contains("nothing was written"));

        // The completed send is described the same way: the turn wrote nothing, and the
        // earlier save is still named.
        let sent = sent_note(&saved_note);
        assert!(sent.contains("nothing was executed"));
        assert!(sent.contains(&saved_note));
        assert!(!sent.contains("nothing was written"));
    }

    /// The clarification branch: a cancelled answer keeps the receipt and never claims
    /// a request was made, and the answer stays local.
    #[test]
    fn a_cancelled_clarification_line_keeps_the_earlier_save() {
        let saved_note = saved_note(std::path::Path::new("/tmp/task.json"), true);
        let line = clarification_cancelled_note(&saved_note);

        assert!(line.starts_with("Cancelled in the clarification window:"));
        assert!(line.contains("the follow-up request was not made"));
        assert!(line.contains("the typed answer stayed on this machine"));
        assert!(line.contains(&saved_note));
        assert!(!line.contains("nothing was written"));
    }

    /// The clarification window's wording names its own button, says the click
    /// sends no request, and points at the consent window, so the button title
    /// itself cannot read as the send.
    #[test]
    fn the_clarification_window_wording_sends_nothing_by_itself() {
        let (headline, body) = pi_max::review::clarification_texts();
        assert!(headline.contains("asked a question"), "{headline}");
        assert!(body.contains("Review answer"), "{body}");
        // The old title read as an immediate send; the window must not use it.
        assert!(!body.contains("Send answer"), "{body}");
        assert!(body.contains("sends nothing"), "{body}");
        assert!(body.contains("send-consent"), "{body}");
        assert!(body.contains("verbatim"), "{body}");
        assert!(body.contains("already saved"), "{body}");
    }

    /// The reported problem: the follow-up consent omitted the model's question,
    /// yet the follow-up request carries it. The wording names the question
    /// verbatim alongside the typed answer, the URL, model, direction and hit
    /// lines, so every piece leaving the machine is shown before the send.
    #[test]
    fn the_follow_up_consent_names_the_question_and_the_typed_answer_verbatim() {
        let matches = vec![pi_max::SearchMatch {
            relative_path: "src/lib.rs".to_string(),
            line_number: 1,
            line: "fn main() {}".to_string(),
        }];
        let (_headline, body) = pi_max::review::send_consent_texts_with_answer(
            "https://example.invalid/v1/chat/completions",
            "test-model",
            "The direction, verbatim.",
            &["src".to_string()],
            &matches,
            0,
            FollowUp::answer("Which window did you mean?", "the Terminal window"),
        );
        assert!(
            body.contains("https://example.invalid/v1/chat/completions"),
            "{body}"
        );
        assert!(body.contains("test-model"), "{body}");
        assert!(body.contains("The direction, verbatim."), "{body}");
        assert!(body.contains("src/lib.rs:1: fn main() {}"), "{body}");
        assert!(body.contains("the Terminal window"), "{body}");
        assert!(body.contains("sent verbatim"), "{body}");
        // The question the server saw in the second request must be named too.
        assert!(body.contains("Which window did you mean?"), "{body}");
        assert!(body.contains("question"), "{body}");
    }

    /// The reported problem: after a cancelled follow-up, the receipt claimed no
    /// direction or hits left the machine, yet the first discovery request had
    /// already gone. The follow-up stop line says which request already happened
    /// and never claims nothing left.
    #[test]
    fn the_follow_up_stop_line_names_the_request_that_already_happened() {
        let saved_note = saved_note(std::path::Path::new("/tmp/task.json"), true);
        // The answer branch's pieces: the question and the typed answer.
        let line = follow_up_stopped_note(
            "Cancelled in the consent window",
            "the model's question and the typed answer",
            &saved_note,
        );

        assert!(line.starts_with("Cancelled in the consent window:"));
        assert!(line.contains("the follow-up request was not made"));
        // Which request already happened is named, not denied.
        assert!(line.contains("The first discovery request was already made"));
        assert!(line.contains("already carried the direction, the entry names and the hit lines"));
        // The false blanket claim is gone: the line never says nothing left.
        assert!(!line.contains("no hit line, direction or entry name left this machine"));
        assert!(line.contains(&saved_note));

        // The clarification cancel names the same request history.
        let clarified = clarification_cancelled_note(&saved_note);
        assert!(clarified.contains("the follow-up request was not made"));
        assert!(clarified.contains("The first discovery request was already made"));
        assert!(clarified.contains(&saved_note));
    }

    /// The reported problem: the correction's cancellation receipt still described
    /// "the model's question and the typed answer" - a question this run never
    /// answered - because the correction branch borrowed the answer branch's
    /// wording. Both continuations now name their own pieces from the one list the
    /// follow-up carries, so neither can report the other's pieces.
    #[test]
    fn a_continuation_stop_line_never_describes_pieces_it_never_carries() {
        let saved_note = saved_note(std::path::Path::new("/tmp/task.json"), true);

        // A correction of a proposal this run never asked a question about.
        let correction = follow_up_stopped_note(
            "Cancelled in the consent window",
            &continuation_pieces("the typed correction", None),
            &saved_note,
        );
        assert!(
            correction.contains("the proposal verbatim and the typed correction"),
            "{correction}"
        );
        // No question and no answer this run never gave is described as sent.
        assert!(!correction.contains("the model's question"), "{correction}");
        assert!(!correction.contains("the typed answer"), "{correction}");
        // The requests that already happened are named, not denied, and the
        // earlier save stands.
        assert!(correction.contains("The first discovery request was already made"));
        assert!(correction.contains(&saved_note));
        assert!(!correction.contains("nothing was written"), "{correction}");

        // The ask continuation names the ask text, and never a typed correction.
        let ask = follow_up_stopped_note(
            "Cancelled in the consent window",
            &continuation_pieces("the ask text the click adds, nothing typed", None),
            &saved_note,
        );
        assert!(
            ask.contains("the proposal verbatim and the ask text"),
            "{ask}"
        );
        assert!(!ask.contains("typed correction"), "{ask}");
        assert!(!ask.contains("the model's question"), "{ask}");

        // With the preserved exchange the earlier question and answer *are* in the
        // follow-up, so the same line names them without overclaiming.
        let kept = Clarification {
            question: "Which window did you mean?".to_string(),
            answer: "The search window.".to_string(),
        };
        let pieces = continuation_pieces("the typed correction", Some(&kept));
        assert!(
            pieces.contains("the earlier question and answer"),
            "{pieces}"
        );
        let with_clarification =
            follow_up_stopped_note("Cancelled in the consent window", &pieces, &saved_note);
        assert!(with_clarification.contains(&pieces), "{with_clarification}");
    }

    /// The nearby case, checked the other way: the pieces a continuation names are
    /// the pieces its own follow-up carries into the consent window, so the
    /// correction never borrows the answer's wording and the ask never borrows the
    /// correction's. Only the wording is built here - nothing is sent or read.
    #[test]
    fn each_continuation_names_the_pieces_its_own_follow_up_carries() {
        let matches = vec![pi_max::SearchMatch {
            relative_path: "src/lib.rs".to_string(),
            line_number: 1,
            line: "fn main() {}".to_string(),
        }];
        let before = pi_max::review::proposal_verbatim("why", Some("Task"), TaskLine::Accepted);
        let correction = "Keep the search window's focus.";

        let correction_pieces = continuation_pieces("the typed correction", None);
        let (_headline, body) = pi_max::review::send_consent_texts_with_answer(
            "https://example.invalid",
            "demo-model",
            "the direction",
            &["src".to_string()],
            &matches,
            0,
            FollowUp::correcting(&before, correction, None),
        );
        // The consent names the typed correction and the proposal, and not the ask
        // text this continuation never sends.
        assert!(body.contains(correction), "{body}");
        assert!(body.contains(&before), "{body}");
        assert!(!body.contains(PROPOSAL_ASK_REQUEST), "{body}");
        assert!(
            correction_pieces.contains("the typed correction"),
            "{correction_pieces}"
        );
        assert!(
            !correction_pieces.contains("question"),
            "{correction_pieces}"
        );

        let ask_pieces = continuation_pieces("the ask text the click adds, nothing typed", None);
        let (_headline, ask_body) = pi_max::review::send_consent_texts_with_answer(
            "https://example.invalid",
            "demo-model",
            "the direction",
            &["src".to_string()],
            &matches,
            0,
            FollowUp {
                earlier: &before,
                typed: PROPOSAL_ASK_REQUEST,
                clarification: None,
            },
        );
        // The ask's consent names the fixed ask text verbatim, and the pieces name
        // that same text as the message this continuation adds.
        assert!(ask_body.contains(PROPOSAL_ASK_REQUEST), "{ask_body}");
        assert!(ask_pieces.contains("the ask text"), "{ask_pieces}");
        assert!(!ask_pieces.contains("typed correction"), "{ask_pieces}");
    }

    #[test]
    fn the_correction_carries_the_app_added_ask_and_the_consent_names_both() {
        let before = pi_max::review::proposal_verbatim(
            "The replacement was in the explanation.",
            Some("run the suite with cargo test"),
            TaskLine::Accepted,
        );
        let correction = "Keep the search window's focus.";

        let typed = correction_typed(correction);
        let ask = correction_ask_request();
        let follow = FollowUp::correcting(&before, &typed, None);

        assert_eq!(follow.typed, format!("{correction}\n\n{ask}"));

        // The one copy of the instruction: the ask is the app label plus the shape
        // after the ask-click lead in PROPOSAL_ASK_REQUEST. If that lead moves, the
        // strip fails here instead of quietly sending a second, false lead.
        let shape = PROPOSAL_ASK_REQUEST
            .strip_prefix(PROPOSAL_ASK_LEAD)
            .expect("the ask-click text leads with its own lead");
        assert_eq!(ask, format!("{CORRECTION_ASK_LABEL}{shape}"));
        assert!(
            ask.contains("each location") && ask.contains("path:line"),
            "{ask}"
        );
        assert!(ask.contains("not typed by you"), "{ask}");
        assert!(!ask.contains("without typing a correction"), "{ask}");

        // The consent body names the ask, the correction and the proposal verbatim,
        // with one explicit Send and Cancel sending nothing.
        let (headline, body) = pi_max::review::send_consent_texts_with_answer(
            "https://example.invalid",
            "demo-model",
            "The direction, verbatim.",
            &["src".to_string()],
            &[],
            0,
            follow,
        );
        assert!(body.contains(&typed), "{body}");
        assert!(body.contains("whichever parts are yours and whichever the app added"));
        assert!(body.contains(&before), "{body}");
        assert!(headline.contains("Send"), "{headline}");
        assert!(body.contains("Cancel or Escape sends nothing"), "{body}");
    }

    /// The local-only case: with no chat configuration the missing setting is named as the
    /// reason for stopping, and the stop still carries the receipt. The check does not
    /// touch the process environment, so it cannot disturb other tests.
    #[test]
    fn a_missing_setting_stops_with_a_named_reason_and_the_receipt() {
        let missing = "PI_MAX_CHAT_URL is not set, so no request can be made";
        let saved_note = saved_note(std::path::Path::new("/tmp/task.json"), false);
        let line = send_stopped_note(&missing, &saved_note);

        assert!(line.starts_with(&missing));
        assert!(line.contains(&saved_note));
        assert!(line.contains("the request was not made"));
        assert!(!line.contains("nothing was written"));

        // A failed send keeps the receipt too, so even the error path cannot deny the save.
        let failed = format!("the model refused the request. {saved_note}");
        assert!(failed.contains(&saved_note));
    }

    /// The reported problem: the final recommendation only appeared in the
    /// terminal and the app quit. The proposal window shows the full response in
    /// this Mac session: the explanation and the `Task:` line verbatim, in the
    /// scrollable read-only panel, and its wording states that the proposal
    /// itself changed nothing and executed nothing.
    #[test]
    fn the_proposal_window_shows_the_explanation_and_the_task_line_verbatim() {
        let explanation = "The hits show where the term lives.\n\nSecond paragraph:  keep the owl GREEN \u{1F989}.";
        let task = "  Search for \"needle\" in src\n\nthen re-run the suite\n";
        let (headline, panel) =
            pi_max::review::proposal_texts(explanation, Some(task), TaskLine::Accepted);

        // Both pieces of the reply appear exactly as the model sent them, with
        // the `Task:` prefix in front of the task text.
        assert!(panel.contains(explanation), "{panel}");
        assert!(panel.contains(&format!("Task: {task}")), "{panel}");
        assert_eq!(panel.matches(explanation).count(), 1, "{panel}");
        // The wording states the proposal itself changed nothing and executed
        // nothing, and that Done only acknowledges what was read.
        assert!(
            panel.contains("the proposal itself changed nothing"),
            "{panel}"
        );
        assert!(panel.contains("nothing was executed"), "{panel}");
        assert!(panel.contains("Done only acknowledges"), "{panel}");
        assert!(
            panel.contains("Cancel or Escape acknowledges nothing"),
            "{panel}"
        );
        // The headline carries the same facts and stays short enough to read.
        assert!(headline.contains("nothing was executed"), "{headline}");
        assert!(headline.contains("nothing was changed"), "{headline}");
        assert!(headline.chars().count() <= 60, "{headline}");

        // The suggested check inside the `Task:` line is stated apart from what
        // this app did, in its own lines: the model's suggestion, not a check this
        // app ran, and whether it covers the change is unknown.
        let suggested = pi_max::review::suggested_check_texts();
        assert!(panel.contains(&suggested), "{panel}");
        assert!(
            panel.contains("is the model's suggestion, not a check this app ran"),
            "{panel}"
        );
        assert!(
            panel.contains("Whether that suggested check covers this change is unknown"),
            "{panel}"
        );
        // Neither fact is reported as a result, and the app never claims to have
        // run the suggested check.
        assert!(panel.contains("not reported"), "{panel}");
        assert!(panel.contains("not as covering the change"), "{panel}");
        assert!(!panel.contains("check passed"), "{panel}");
        assert!(!panel.contains("tests passed"), "{panel}");
        // Each of the two statements appears exactly once, so neither is doubled
        // and the two are stated separately rather than merged.
        assert_eq!(
            panel.matches("is the model's suggestion").count(),
            1,
            "{panel}"
        );
        assert_eq!(
            panel.matches("covers this change is unknown").count(),
            1,
            "{panel}"
        );
        // The suggested-check lines say what ran and what did not nowhere: the
        // panel states it once, in the proposal note, so the uncertainty stays
        // short and is quick to spot rather than crowding out the task line.
        let check_lines = pi_max::review::suggested_check_texts();
        assert!(check_lines.chars().count() < 300, "{check_lines}");
        for repeated in [
            "no command was executed here",
            "no test was run here",
            "nothing was executed here",
        ] {
            assert!(!check_lines.contains(repeated), "{check_lines}");
        }
        assert_eq!(panel.matches("nothing was executed").count(), 1, "{panel}");

        // A reply with no `Task:` line is shown as none, never as a blank section.
        let (_, none_panel) = pi_max::review::proposal_texts(explanation, None, TaskLine::Absent);
        assert!(none_panel.contains("Task: none"), "{none_panel}");
        assert!(none_panel.contains(explanation), "{none_panel}");
        // With no task line there is no suggested check to describe, so neither
        // statement is shown for a reply that carried none.
        assert!(
            !none_panel.contains("is the model's suggestion"),
            "{none_panel}"
        );
        assert!(
            !none_panel.contains("covers this change is unknown"),
            "{none_panel}"
        );
    }

    /// The receipt after the proposal window respects the earlier approved task
    /// save: the acknowledgement and cancel lines both name the file the run
    /// already wrote and never say the run wrote nothing.
    #[test]
    fn the_receipt_after_the_proposal_window_respects_the_earlier_save() {
        let task_file = std::path::Path::new("/tmp/data/project-directions/x.approved-task.json");
        let saved_note = saved_note(task_file, true);

        // Done: the turn proposed only, and the save this run already made stands.
        let sent = sent_note(&saved_note);
        assert!(sent.contains("nothing was executed"), "{sent}");
        assert!(sent.contains(&saved_note));
        assert!(sent.contains("already saved"));
        assert!(!sent.contains("nothing was written"), "{sent}");

        // Cancel: nothing beyond this point happened, but the earlier save stands.
        let cancelled = proposal_cancelled_note(&saved_note);
        assert!(
            cancelled.starts_with("Cancelled in the proposal window:"),
            "{cancelled}"
        );
        assert!(
            cancelled.contains("Nothing was executed by this window"),
            "{cancelled}"
        );
        assert!(cancelled.contains(&saved_note));
        assert!(!cancelled.contains("nothing was written"), "{cancelled}");

        // The proposal wording itself never claims a write either.
        let (headline, panel) =
            pi_max::review::proposal_texts("why", Some("Task"), TaskLine::Accepted);
        assert!(!panel.contains("wrote"), "{panel}");
        assert!(!headline.contains("wrote"), "{headline}");
    }

    /// The correction branch: the correction box wording names its own button,
    /// says the click sends nothing, points at the consent window, and ends the
    /// run on Cancel, so the button title cannot read as the send.
    #[test]
    fn the_correction_box_wording_sends_nothing_by_itself() {
        let (headline, body) = pi_max::review::proposal_correction_texts();
        assert!(headline.contains("Correct this proposal"), "{headline}");
        assert!(body.contains("Review correction"), "{body}");
        assert!(body.contains("sends nothing"), "{body}");
        assert!(body.contains("send-consent"), "{body}");
        assert!(body.contains("verbatim"), "{body}");
        assert!(body.contains("already saved"), "{body}");
        assert!(body.contains("ends the run"), "{body}");
        // The old clarification title is not reused here either.
        assert!(!body.contains("Review answer"), "{body}");
    }

    /// The "before" of the before/after review: the proposal verbatim exactly as
    /// the proposal window shows it, and a reply with no `Task:` line as none,
    /// never as a blank section.
    #[test]
    fn the_proposal_verbatim_matches_what_the_window_shows() {
        let explanation = "The hits show where the term lives.";
        let task = "run the suite with cargo test";

        let before = pi_max::review::proposal_verbatim(explanation, Some(task), TaskLine::Accepted);
        assert!(before.contains(explanation), "{before}");
        assert!(before.contains(&format!("Task: {task}")), "{before}");

        let none = pi_max::review::proposal_verbatim(explanation, None, TaskLine::Absent);
        assert!(none.contains("Task: none"), "{none}");
        assert!(none.contains(explanation), "{none}");
    }

    /// The reported trial: the replacement sat in the explanation and the `Task:`
    /// line was rejected, so the correction consent must name the proposal being
    /// corrected and the typed correction verbatim, alongside the URL, model,
    /// direction and hit lines, before the send.
    #[test]
    fn the_correction_consent_names_the_proposal_and_the_typed_correction_verbatim() {
        let matches = vec![pi_max::SearchMatch {
            relative_path: "src/lib.rs".to_string(),
            line_number: 1,
            line: "fn main() {}".to_string(),
        }];
        let before = pi_max::review::proposal_verbatim(
            "The replacement was in the explanation.",
            Some("run the suite with cargo test"),
            TaskLine::Accepted,
        );
        let correction = "Keep the search window's focus, not the Terminal window.";

        let (_headline, body) = pi_max::review::send_consent_texts_with_answer(
            "https://example.invalid/v1/chat/completions",
            "test-model",
            "The direction, verbatim.",
            &["src".to_string()],
            &matches,
            0,
            FollowUp::correcting(&before, correction, None),
        );
        // Every piece the correction request carries is named.
        assert!(
            body.contains("The replacement was in the explanation."),
            "{body}"
        );
        assert!(
            body.contains("Task: run the suite with cargo test"),
            "{body}"
        );
        assert!(body.contains(correction), "{body}");
        assert!(body.contains("sent verbatim"), "{body}");
        assert!(
            body.contains("https://example.invalid/v1/chat/completions"),
            "{body}"
        );
        assert!(body.contains("test-model"), "{body}");
        assert!(body.contains("The direction, verbatim."), "{body}");
        assert!(body.contains("src/lib.rs:1: fn main() {}"), "{body}");
        // The wording covers both follow-up shapes without claiming only one.
        assert!(body.contains("question"), "{body}");
        assert!(body.contains("correcting"), "{body}");
    }

    /// The proposal window note now names the correction branch, while the old
    /// facts stay: Done only acknowledges, Cancel acknowledges nothing and ends
    /// the run, and the proposal itself changed nothing.
    #[test]
    fn the_proposal_window_note_names_the_correction_branch() {
        let (headline, panel) =
            pi_max::review::proposal_texts("why", Some("Task"), TaskLine::Accepted);
        assert!(panel.contains("Correct the proposal"), "{panel}");
        assert!(panel.contains("fresh"), "{panel}");
        assert!(panel.contains("send-consent"), "{panel}");
        // The old statements are untouched.
        assert!(panel.contains("Done only acknowledges"), "{panel}");
        assert!(
            panel.contains("Cancel or Escape acknowledges nothing"),
            "{panel}"
        );
        // The correction branch does not claim a write or a send.
        assert!(!panel.contains("wrote"), "{panel}");
        assert!(!panel.contains("check passed"), "{panel}");
        assert_eq!(panel.matches("nothing was executed").count(), 1, "{panel}");
        assert!(headline.contains("nothing was executed"), "{headline}");
    }

    /// The reported false claim: the model fenced its reply and the `Task:` line was
    /// visible in it, yet the window said the reply carried no `Task:` line. A
    /// refused line is now told apart from an absent one, and the refusal claims no
    /// approval and weakens no rule.
    #[test]
    fn the_proposal_window_tells_a_refused_task_line_apart_from_an_absent_one() {
        let explanation = "```text\nTask: run cargo test --offline\n```";

        // A visible line the rules refused: never reported as an absent line.
        let (_, refused) = pi_max::review::proposal_texts(
            explanation,
            None,
            TaskLine::Rejected(pi_max::proposal::TaskRejection::ToolCallShaped),
        );
        assert!(refused.contains("Task: none accepted"), "{refused}");
        assert!(
            refused.contains("did carry a visible Task: line"),
            "{refused}"
        );
        assert!(refused.contains("fenced"), "{refused}");
        assert!(refused.contains(explanation), "{refused}");
        // Nothing was approved from it, and the reply stays explanation-only.
        assert!(refused.contains("The rules are unchanged"), "{refused}");
        assert!(refused.contains("nothing was approved"), "{refused}");
        assert!(refused.contains("explanation only"), "{refused}");
        // It never claims the line was missing.
        assert!(
            !refused.contains("the reply carried no Task: line"),
            "{refused}"
        );
        // And no suggested check is described for a line that was not accepted.
        assert!(!refused.contains("is the model's suggestion"), "{refused}");

        // A reply that really carried no `Task:` line still says so.
        let (_, absent) = pi_max::review::proposal_texts("No task here.", None, TaskLine::Absent);
        assert!(
            absent.contains("Task: none - the reply carried no Task: line."),
            "{absent}"
        );
        assert!(!absent.contains("none accepted"), "{absent}");
    }

    /// The resent "before" carries the same account, so the correction consent names
    /// a refused `Task:` line as refused and never as missing.
    #[test]
    fn the_resent_before_keeps_the_refused_task_line_account() {
        let before = pi_max::review::proposal_verbatim(
            "```text\nTask: run cargo test --offline\n```",
            None,
            TaskLine::Rejected(pi_max::proposal::TaskRejection::ToolCallShaped),
        );
        assert!(before.contains("Task: none accepted"), "{before}");
        assert!(
            !before.contains("the reply carried no Task: line"),
            "{before}"
        );

        let (_headline, body) = pi_max::review::send_consent_texts_with_answer(
            "https://example.invalid/v1/chat/completions",
            "test-model",
            "The direction, verbatim.",
            &["src".to_string()],
            &[],
            0,
            FollowUp::correcting(&before, "Keep the search window.", None),
        );
        // The consent names the account the window showed, not a missing line.
        assert!(body.contains("Task: none accepted"), "{body}");
        assert!(!body.contains("the reply carried no Task: line"), "{body}");
    }

    /// The reported loss: after answering which window, the correction consent and
    /// the third request both dropped that question and that answer. The consent now
    /// names the preserved clarification verbatim, alongside every other piece the
    /// request carries.
    #[test]
    fn the_correction_consent_names_the_preserved_clarification() {
        let matches = vec![pi_max::SearchMatch {
            relative_path: "src/lib.rs".to_string(),
            line_number: 1,
            line: "fn main() {}".to_string(),
        }];
        let before = pi_max::review::proposal_verbatim(
            "The replacement was in the explanation.",
            Some("focus the Terminal window"),
            TaskLine::Accepted,
        );
        let correction = "Keep the search window's focus, not the Terminal window.";
        let clarification = ("Which window did you mean?", "The search window.");

        let (_headline, body) = pi_max::review::send_consent_texts_with_answer(
            "https://example.invalid/v1/chat/completions",
            "test-model",
            "The direction, verbatim.",
            &["src".to_string()],
            &matches,
            0,
            FollowUp::correcting(&before, correction, Some(clarification)),
        );
        // The question and the answer already given are named verbatim, and the
        // wording says they are kept rather than lost.
        assert!(body.contains("Which window did you mean?"), "{body}");
        assert!(body.contains("The search window."), "{body}");
        assert!(body.contains("kept and sent again verbatim"), "{body}");
        assert!(body.contains("so it is not lost"), "{body}");
        // The other pieces the correction request carries are still named.
        assert!(body.contains(&before), "{body}");
        assert!(body.contains(correction), "{body}");
        assert!(
            body.contains("https://example.invalid/v1/chat/completions"),
            "{body}"
        );
        assert!(body.contains("test-model"), "{body}");
        assert!(body.contains("The direction, verbatim."), "{body}");
        assert!(body.contains("src/lib.rs:1: fn main() {}"), "{body}");
        // Cancelling still sends nothing, so the wording keeps that fact.
        assert!(body.contains("Cancel or Escape sends nothing"), "{body}");

        // An answer follow-up with no earlier exchange names no clarification.
        let (_headline, plain) = pi_max::review::send_consent_texts_with_answer(
            "https://example.invalid/v1/chat/completions",
            "test-model",
            "The direction, verbatim.",
            &["src".to_string()],
            &matches,
            0,
            FollowUp::answer("Which window did you mean?", "The search window."),
        );
        assert!(
            !plain.contains("The clarification from the earlier exchange"),
            "{plain}"
        );
    }

    /// The window's own body note names the preserved clarification too, so the
    /// reviewer knows it is in the request and in the panel before sending.
    #[test]
    fn the_consent_window_body_names_the_preserved_clarification() {
        let (message, informative, _panel) = pi_max::review::send_consent_window_with_answer(
            "https://example.invalid/v1/chat/completions",
            "test-model",
            "The direction, verbatim.",
            &["src".to_string()],
            &[],
            0,
            Some(FollowUp::correcting(
                "the proposal, verbatim",
                "the correction",
                Some(("Which window did you mean?", "The search window.")),
            )),
        );
        assert!(informative.contains("earlier question"), "{informative}");
        assert!(
            informative.contains("answer you already gave"),
            "{informative}"
        );
        assert!(message.contains("Send"), "{message}");

        // Without a clarification the note stays as it was.
        let (_message, plain, _panel) = pi_max::review::send_consent_window_with_answer(
            "https://example.invalid/v1/chat/completions",
            "test-model",
            "The direction, verbatim.",
            &["src".to_string()],
            &[],
            0,
            Some(FollowUp::answer(
                "Which window did you mean?",
                "The search window.",
            )),
        );
        assert!(!plain.contains("answer you already gave"), "{plain}");
    }
}

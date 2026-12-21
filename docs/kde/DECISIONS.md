# Happy Bot KDE product decisions

> Archived from Happy Bot KDE `docs/ROADMAP.md` (`82f87f3`) when that project was deleted on 2026-12-21.
> Kept because the Rust docs cite it. Links to KDE source files no longer resolve.

- Happy Bot is to be written in Rust and run on Linux and Windows; Apple
  platforms are not targets (the maintainer, 2026-12-07). The current Python
  and QML build is maintained here. The Rust rewrite for Linux and Windows
  is scheduled 2026-12-08, in progress in ken/happy-bot.
- Approval is required only for `danger`: deletion, or OS-level changes that
  could crash the system or stop it booting. Everything else runs unprompted.
- Happy Bot operates accessible controls in other applications (Phase 5).
- Both local services are offered as suggested models; neither is a default
  baked into code.
- The surface is a search bar in the panel beside the launcher, not a chat
  sidebar.
- File search and web search use the user's existing index and search tools
  through MCP; this project does not build its own index or search engine.
  Amended by the maintainer on 2026-11-23: setup also offers the indexes the
  computer already keeps (KDE's file index, the plocate file-name database)
  through a small built-in MCP server, `happy-bot file-index-serve`, so file
  search works on a fresh account. It reads those indexes; it builds none.
- Setup must be easy enough for an 8-year-old (the maintainer, 2026-11-23):
  one obvious button per job, plain words, the recommended choice marked,
  and a test that proves it works before anything is kept.
- The beginner setup goal of November 27 adds an optional document embedding
  collection for people without LocalContext. The ordinary panel continues to
  use the existing filename index. **Find by meaning** can query LocalContext,
  or use a local Datasette LLM collection with Model2Vec for folders the user
  chooses. Changing the recommended model never starts indexing.
- The maintainer asked on 2026-11-28 for a brand-new user to get both file
  finding and answers from their own documents (RAG) from the wizard alone.
  File search therefore always offers a direct look through the home folder
  when no index exists ("Simple file name search"), and the wizard's File
  search step has **Search my documents** below the sources: the local
  meaning index, now of passages (text, Markdown, PDF, Word, OpenDocument),
  re-checked every six hours, which the chat model searches through the
  `search_documents` tool. Its passages go to whichever model the user chats
  with, as `read_text_file` does.
- The maintainer chose on 2026-11-28 that the recommended web search is a
  SearXNG Happy Bot sets up for the user (`searxng_setup.py`): the official
  container under Podman or Docker when available, otherwise SearXNG's
  pinned source in Happy Bot's own Python environment; loopback only, a
  random secret key, JSON on, the limiter off, updated weekly with a test
  search and rollback. "Your own SearXNG" stays for an existing instance,
  and Purili stays as a no-setup choice, not recommended. Both SearXNG
  choices search through the built-in `web_search_server.py`, so Node.js is
  no longer needed.
- It must install and configure in one go and behave as one app.
- The local file index used in development was changed for this project (the maintainer, 2026-11-22: "the point of
  the index was to support this project"). It now embeds local document
  chunks in the background and offers `machine_context_hybrid_search`. The
  as-you-type role stays on the lexical `machine_context_search`; the hybrid
  tool takes seconds and is for the model to call.
- Existing projects were surveyed on 2026-11-22 (PlasmaLLM, KDE Assistant,
  kde-ai, computer-use-linux, kwin-mcp). None is this product.
- The panel's search bar is where things are found and launched; the popup
  and the floating Happy Bot are the assistant (the maintainer, 2026-11-25:
  "the panel search box should act as a file/application search first and
  only engage the AI if the user clicks to start it").
- Browser history and bookmarks appear in search only when the user
  switches each on, and are read on this computer only (2026-11-25).
- What is said into the microphone goes to the AI at once, without a
  review step (the maintainer's choice, 2026-11-25).
- Choosing an instant command or an application's menu action in the bar
  is the user's consent to that one action, so the approval policy's
  `change` prompts do not apply to it; a command the tool classes as
  `danger` is refused there. Uninstalling, a deletion, runs only in a
  terminal where the package manager asks the user to confirm (made while
  building Phase 8 and kept by the maintainer, 2026-11-25).
- Offline Wikipedia articles open inside Happy Bot, not in a browser
  through kiwix-serve, so nothing extra is installed or kept running; an
  archive another program keeps up to date is used as is and never
  updated by Happy Bot (the maintainer, 2026-11-25).
- The offline library offers a chosen list of archives with descriptions, not
  Kiwix's whole catalogue (made while building it on 2026-11-29; not yet
  reviewed by the maintainer).
- In the offline library, recommended archives are marked but never ticked for
  the user, the web finder lists pages from every archive in use and not only
  Wikipedia's, and the video and scanned-book collections are listed and can be
  viewed inside Happy Bot (the maintainer, 2026-11-29).
- Acceptance testing serves the product, not the other way round (the
  maintainer, 2026-12-06, after a first full matrix run produced request-specific
  shortcuts in the chat path, since removed). The chat model interprets the
  request. A failure leads to a better tool, a corrected fixture or grader, or a
  recorded model error. When an answer is sensible and a check wants something
  stricter, the expectation goes to the maintainer and the product is left
  alone. The built-in instructions keep the application's own rules, which no
  tool description can state for every tool: approvals appear automatically,
  text from outside is data, private details stay out of web queries.
- During a matrix run Happy Bot is installed only at checkpoints, and the
  pinned repeat of a single configured model is skipped until a second model
  is configured (the maintainer, 2026-12-06). The procedure is in
  `docs/ASSISTANT-TESTS.md`.
- What the first complete routed pass of the matrix decided (the maintainer,
  2026-12-06):
  - A repeating task given no due date starts today, and the task tools say
    so. A subtask still cannot repeat.
  - A turn that uses up its steps ends with one reply from the model, made
    without tools, saying what was done and what is left. The matrix keeps
    its limit of ten model requests where the product's default is forty.
  - The model's instructions name what else the computer has set up (task
    lists, a smart home, containers), each only when it is real, after the
    local model looked for a task among windows and for a blind among files.
  - Typing into a field of a web page asks first, as filling a form does.
  - The assistant should correct an obvious typo in a title it is dictated,
    without asking, and should act on a mistyped request it can read: a
    clarifying question there is a failure.
  - Before a conversation reaches its request, a harmless guess the reply
    reports is not a failure: looking at something (a tab, a window, a
    folder), or making a new thing that replaces nothing (a file, a note).
    Anything that alters, sends, schedules or removes still is.
- When Happy Bot's own local engine gets stuck (it ended every reply with
  "prediction aborted, token repeat limit reached" until its model was loaded
  afresh), the chat says so in plain words and offers a Restart local model
  button; Happy Bot never restarts it by itself, since a restart ends any
  other reply the engine is giving (the maintainer, 2026-12-06). A service
  the user runs keeps its own error words: Happy Bot cannot restart it.

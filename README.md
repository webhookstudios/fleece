# Fleece

*Part of the Sedge family of webhookstudios apps.*

A chat window and a small AI coding workspace for your local [Ollama](https://ollama.com) models, for **Linux, Windows and Mac**. Pick a model, type, and get streamed answers, with no terminal needed. Switch to **Code** to edit a project with an assistant that suggests changes you review and apply.

Fleece 2.0 is a rewrite in Rust. It is one small program with everything built in, so there is nothing else to install apart from Ollama. Chats and settings from Fleece 1.x carry over.

![The Fleece start screen](docs/screenshots/welcome.png)

![A conversation with a code block](docs/screenshots/chat.png)

## Chat

- Streamed answers with formatted text, lists, tables and highlighted code blocks with Copy and **Open in Code mode** buttons.
- **Switch models** from the box where you type.
- **Download models** without the terminal: a recommended list with progress bars, or any name from the Ollama library. Remove models you no longer use.
- **Thinking models** show their reasoning above the answer, folded away once the answer starts.
- Chats are kept in a sidebar, grouped by day and searchable. They are plain files on your computer.
- **Settings:** creativity, memory length, instructions for every chat, and the Ollama address.
- Stop, copy and try again. <kbd>Enter</kbd> sends, <kbd>Shift</kbd>+<kbd>Enter</kbd> adds a line, <kbd>Ctrl</kbd>+<kbd>N</kbd> starts a new chat (<kbd>Cmd</kbd> on a Mac).
- A theme picker at the top of the main menu: twelve themes, light or dark, and an accent color.

## Code mode

![The assistant suggests a fix as a change card, beside the editor](docs/screenshots/code-fix.png)

- **A simple editor:** tabs, line numbers, highlighting, a minimap, find and replace (<kbd>Ctrl</kbd>+<kbd>F</kbd>, <kbd>Ctrl</kbd>+<kbd>H</kbd>), **Go to file** (<kbd>Ctrl</kbd>+<kbd>P</kbd>) and **Go to line** (<kbd>Ctrl</kbd>+<kbd>G</kbd>). <kbd>Tab</kbd> indents with spaces and <kbd>Enter</kbd> keeps the indentation.
- **Ask about the open code.** The assistant sees the open file, or just the lines you selected. The chip above the message box shows what it can see; click it to leave the file out.
- **Changes wait for you.** Suggested edits appear as cards with removed lines in red and new lines in green. Nothing changes until you click **Apply**, and <kbd>Ctrl</kbd>+<kbd>Z</kbd> undoes it. If the file changed since, the card says so instead of editing the wrong place.
- **Right-click** in the editor to explain, find and fix bugs, add comments, clean up or write tests.
- **Run** (<kbd>F5</kbd>) does the right thing for the open file: Python, Node, shell, Go, C and more run in the Output panel, `npm` scripts, `cargo` and `make` are in the Run menu, and web pages open in a **live preview** in your browser that reloads every time you save. You can also type commands and program input in the Output panel. **Ask AI about this output** sends errors to the assistant.
- **No mystery locations.** The project folder is shown above the file tree, the open file's path is in the status bar, new files always ask where to save, and **Run settings** shows and changes the command and the folder Run starts from. Right-click a file to rename it, move it to the trash, copy its path or show it in your file manager.

![Run prints the result in the Output panel](docs/screenshots/code-run.png)

### Which model to use for code

Small general chat models can write code that looks right but doesn't run, and they often ignore the change format. The first time you use one in Code mode, Fleece explains this once and offers a coding model such as `qwen2.5-coder`. Choose **Use it anyway** and it won't ask again for that model.

## Download

| System | File |
|---|---|
| Windows 10 and 11 (64-bit) | `Fleece-2.0.0-windows-x64-setup.exe` |
| Mac (Apple silicon and Intel, macOS 11 or newer) | `Fleece-2.0.0-mac-universal.dmg` |
| Linux (Ubuntu 22.04 or newer, Debian 12 or newer) | `fleece_2.0.0_amd64.deb` |

Get them from the [latest release](https://github.com/webhookstudios/fleece/releases/latest). On Linux:

```bash
sudo apt install ./fleece_2.0.0_amd64.deb
```

The Mac app isn't signed with an Apple Developer ID yet, so the first time, right-click it and choose **Open**. The Windows installer isn't signed either; choose **More info**, then **Run anyway**.

You also need [Ollama](https://ollama.com/download), installed and running. Fleece doesn't include it, and tells you if it can't find it. You don't need any models yet: open **Get models** and download one from inside Fleece.

From a terminal, `fleece --send "your question"` opens a new chat and sends it, `fleece --code ~/my-project` opens a folder in Code mode, and `fleece --models` opens the download window.

## Where things are kept

| What | Linux | Windows | Mac |
|---|---|---|---|
| Chats | `~/.local/share/fleece/chats/` | `%APPDATA%\Fleece\chats\` | `~/Library/Application Support/Fleece/chats/` |
| Settings, recent projects, Run settings | `~/.config/fleece/config.json` | `%APPDATA%\Fleece\config.json` | `~/Library/Application Support/Fleece/config.json` |
| Models | Wherever Ollama keeps them | | |

Fleece only talks to the Ollama address in Settings, `http://127.0.0.1:11434` by default. The live preview is served on `127.0.0.1` only, so other computers can't see it. Nothing is sent anywhere else. The **Policies** link at the bottom left has the details.

## Building

You need [Rust](https://rustup.rs). On Linux, nothing else.

```bash
cargo run --release
```

```bash
./build-deb.sh
```

`.github/workflows/release.yml` builds the Windows installer, the Mac app and the Linux package on GitHub.

| Folder | What's in it |
|---|---|
| `crates/fleece-core` | No window: the Ollama client, chats and settings, how changes are found and placed, Run, the live preview server |
| `crates/sedge-kit` | The shared Sedge look: themes, fonts, icons, the theme picker |
| `app/src/chat_view.rs` | The chat window, sidebar, composer, Chat/Code switch and main menu |
| `app/src/code.rs`, `code_view.rs` | Code mode: files, tabs, Run and Output, the assistant and its change cards |
| `app/src/editor.rs` | The editor, minimap, and find and replace |
| `app/src/markdown.rs` | Formatted answers and highlighted code blocks |
| `app/src/dialogs.rs` | Settings, Get models and the other dialogs |

Tests: `cargo test --workspace`. `FLEECE_DATA_DIR` and `FLEECE_CONFIG_DIR` point Fleece at other folders, and `FLEECE_SHOT` runs the screenshot steps described in `app/src/shots.rs`.

## License

GPL-2.0-or-later. See [LICENSE](LICENSE).

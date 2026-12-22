# Fleece

*Part of the Sedge family of webhookstudios apps.*

Chat, code and make pictures with AI on your own computer, using your local [Ollama](https://ollama.com) models for chat and code, for **Linux, Windows and Mac**. Pick a model, type, and get streamed answers, with no terminal needed. Switch to **Code** to edit a project with an assistant that suggests changes you review and apply.

Fleece 2.0 is a rewrite in Rust. It is one small program with everything built in, so there is nothing else to install apart from Ollama. Chats and settings from Fleece 1.x carry over.

![The Fleece start screen](docs/screenshots/welcome.png)

![A conversation with a code block](docs/screenshots/chat.png)

## Chat

- Streamed answers with formatted text, lists, tables and highlighted code blocks with Copy and **Open in Code mode** buttons.
- **Switch models** from the box where you type.
- **Download models** without the terminal, from small ones to 120B. Each shows whether it runs fast, well, slowly or not at all on your computer.
- **Search Hugging Face** for community models and pick a size. Ollama does the downloading, so models split into several files aren't available yet.
- **Update Ollama** from Fleece when a model needs a newer version. Fleece uses Ollama's own installer and asks first.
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

## Images

Type a description and get a picture, made on your own graphics card.

- The first visit sets it up: agree to the model license, then **Quick start** (RealVisXL V5.0 plus face and style matching, about 11 GB) or choose what to download. Nothing is downloaded until you ask.
- **Create** one to four pictures, or **Batch**: a model in Ollama writes a list of descriptions you can edit, then makes them all.
- **Start from a picture** to keep its layout, its style or a face.
- Needs a graphics card with Vulkan (8 GB or more); on Linux, Ubuntu 24.04 or newer.

**Private by design.** Pictures and the words for them are held in memory only. A picture is written to disk only when you save it, and saved files carry no description or settings. Nothing you type or make is sent anywhere, and Ollama's cloud models are never offered here.

## Download

| System | File |
|---|---|
| Windows 10 and 11 (64-bit) | `Fleece-2.0.2-windows-x64-setup.exe` |
| Mac (Apple silicon and Intel, macOS 11 or newer) | `Fleece-2.0.2-mac-universal.dmg` |
| Linux (Ubuntu 22.04 or newer, Debian 12 or newer) | `fleece_2.0.2_amd64.deb` |

Get them from the [latest release](https://github.com/webhookstudios/fleece/releases/latest). On Linux:

```bash
sudo apt install ./fleece_2.0.2_amd64.deb
```

The Mac app isn't signed with an Apple Developer ID yet, so the first time, right-click it and choose **Open**. The Windows installer isn't signed either; choose **More info**, then **Run anyway**.

You also need [Ollama](https://ollama.com/download), installed and running. Fleece doesn't include it, and tells you if it can't find it. You don't need any models yet: open **Get models** and download one from inside Fleece.

From a terminal, `fleece --send "your question"` opens a new chat and sends it, `fleece --code ~/my-project` opens a folder in Code mode, and `fleece --models` opens the download window.

## Where things are kept

| What | Linux | Windows | Mac |
|---|---|---|---|
| Chats | `~/.local/share/fleece/chats/` | `%APPDATA%\Fleece\chats\` | `~/Library/Application Support/Fleece/chats/` |
| Settings, recent projects, Run settings | `~/.config/fleece/config.json` | `%APPDATA%\Fleece\config.json` | `~/Library/Application Support/Fleece/config.json` |
| Chat and code models | Wherever Ollama keeps them | | |
| Image engine, models and settings | `~/.local/share/fleece/images/`, `~/.config/fleece/images/` | `%LOCALAPPDATA%\Fleece\images\` | `~/Library/Application Support/Fleece/images/` |

Your chats go only to the Ollama address in Settings, `http://127.0.0.1:11434` by default. The live preview is served on `127.0.0.1` only, so other computers can't see it. Fleece goes online itself only when you search Hugging Face, look up a model's sizes, or check for or install an Ollama update. Your chats and files are never sent. The **Policies** link at the bottom left has the details.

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
| `crates/fleece-core` | No window: the Ollama client, chats and settings, how changes are found and placed, what fits this computer, Hugging Face search, updating Ollama, Run, the live preview server |
| `crates/sedge-kit` | The shared Sedge look: themes, fonts, icons, the theme picker |
| `app/src/chat_view.rs` | The chat window, sidebar, composer, Chat/Code switch and main menu |
| `app/src/code.rs`, `code_view.rs` | Code mode: files, tabs, Run and Output, the assistant and its change cards |
| `app/src/editor.rs` | The editor, minimap, and find and replace |
| `app/src/markdown.rs` | Formatted answers and highlighted code blocks |
| `app/src/dialogs.rs` | Settings, Get models and the other dialogs |

Tests: `cargo test --workspace`. `FLEECE_DATA_DIR` and `FLEECE_CONFIG_DIR` point Fleece at other folders, and `FLEECE_SHOT` runs the screenshot steps described in `app/src/shots.rs`.

## License

GPL-2.0-or-later. See [LICENSE](LICENSE).

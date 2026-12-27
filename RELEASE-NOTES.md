# Fleece 2.2.2

Fleece can now make pictures and speech, answer questions about your files, work on code by itself, and run bigger and better models. All of it runs on your own computer.

## Also

- **New: AppImage for Linux.** One file that runs without installing.

## Images

- **A new tab beside Chat and Code:** make pictures from words on your own computer, one at a time or in batches, or start from a picture of your own.
- **Pick a shape and a resolution:** shapes show their proportions, such as 16:9, and each comes in three sizes, up to 2048 × 2048 for a square. The larger sizes add detail and take longer.
- **Better faces:** small faces are found, drawn again up close and blended back in. **Extra** adds a second, closer pass, and you can turn it off.
- **See batch pictures large:** click a finished picture in the list to open it, then use the arrows to step through the rest.
- **Private:** pictures and descriptions stay in memory unless you save a picture. **Save all** can add a list of the descriptions, which is off unless you turn it on. They are never sent anywhere.
- **Fix part of a picture:** paint over a spot, then say what should be there, take it away, or have it drawn better. Everything you don't paint stays exactly as it was. Works on your own pictures too. Taking things away needs a 208 MB add-on.
- **Enlarge:** make a picture two or four times larger with sharper edges. This needs a 67 MB add-on.
- **Only if you want it:** the image engine and models are downloaded when you ask. The recommended set is about 11 GB.
- **What it needs:** a graphics card with Vulkan and 8 GB of memory or more. On Linux, Images needs Ubuntu 24.04 or newer; the rest of Fleece still works on 22.04.

## Speech

- **Another new tab:** type, paste or open text and hear it in one of 13 natural voices, American or British. Save it as MP3 or WAV.
- **Yours to use:** the voices' license allows using what you make, also in paid work.
- **No graphics card needed:** the voices are a 170 MB download. English only for now.

- **Write down:** turn a recording or a video's sound into text, with times, and save it as text or subtitles. It needs a 78 MB or 250 MB download. Recordings are never kept.

## More in Chat

- **Talk instead of typing:** press the microphone, speak, and your words appear in the message box to check before you send them.
- **Ask about a whole folder:** point a chat at a folder of PDFs, Word documents and text. Fleece finds the parts that fit each question, and every answer lists the files it looked in.
- **Saved instructions:** write instructions once, such as "Proofread this", and pick them for any chat.
- **Edit a message** you sent and send it again, or have an answer **read aloud**.
- **Rename, pin and save chats:** use the ⋯ beside a chat. Save one as a Word document or Markdown.

## Files and pictures in Chat

- **Ask about your own files:** drop PDFs, Word documents, text or pictures on the chat, or use the paper clip. Pictures need a model that can see them, and Fleece points you to one. Pictures are never saved with the chat.

## Offline mode, and a clear promise

- **Offline mode:** one button at the top blocks every internet connection Fleece makes.
- **Keep chats** and **Keep Code history:** two switches in Settings. Turn one off to clear your chats, or forget your recent projects, whenever Fleece closes.
- Code: the Output panel no longer grows until it covers the editor.
- Links on the Images pages open in your web browser again.
- **A first-launch page** says what stays private, when Fleece goes online, and what the licenses mean. Nothing you do is collected, online or offline.
- **Only local models:** models that run on Ollama's servers are no longer listed.

## Bigger and better models

- **Get models is new:** 16 recommended models, from small ones for older computers to very large ones, each with its download size.
- **Know before you download:** every model says whether it runs fast, runs well, is slow or is too big for your computer. A "Good match" label marks the best place to start.
- **Hugging Face:** pick from popular models, or search thousands more and choose a size. The popular ones were all checked to download with Ollama.
- **Update Ollama from Fleece:** when a model needs a newer Ollama, Fleece offers to update it and then carries on with the download. You can also check for updates under **On this computer**. On Windows and Mac, Fleece downloads Ollama's own installer and opens it for you.

## An agent in Code

- **Agent, beside Ask:** describe what to build or change, and the model works on your project by itself. It reads and writes files, runs commands, reads the errors and fixes them. The editor stays open, so you can watch and edit too.
- **You choose how much it may do:** **Check with me** asks before every change and command, **Ask on big steps** asks before commands, deleting and anything outside the project, and **Hands-free** never asks. Each project remembers its own.
- **Review and undo:** see every file a task changed, line by line, or put them all back. Undo covers the files in your project, not what a command did elsewhere.
- **Know which models can do it:** the first time, Fleece shows which of your models are up to it and which better ones fit your computer.

## Smaller changes

- Sliders have a smaller handle, and the number beside them lines up.
- Download progress is now a ring that closes as the download goes on, with the stop button inside.
- Settings: names and descriptions no longer get squeezed into a narrow column, and the thinking option is a clear on/off switch.
- Tables in answers use the full width with readable columns, line breaks inside them work, and special hyphens and symbols no longer show as boxes.
- Clearer messages when a model can't be downloaded.
- The Privacy page lists every place Fleece connects to, and when.
- Easier to read in light themes: the words on selected buttons, links and text boxes stand out.
- Settings and other windows scroll when Fleece's window is small, and the top bar no longer overlaps.
- Images > Batch writes as many pictures as you ask for, even for a narrow subject.

## Installing

| System | File |
| --- | --- |
| Linux (Ubuntu 22.04 or newer) | `fleece_2.2.2_amd64.deb`, or `Fleece-2.2.2-linux-x86_64.AppImage` |
| Windows 10 and 11 | `Fleece-2.2.2-windows-x64-setup.exe` |
| Mac | `Fleece-2.2.2-mac-universal.dmg` |

The Windows and Mac files aren't signed with a paid certificate. On Windows choose **More info**, then **Run anyway**. On a Mac, open the app once, then choose **Open Anyway** under System Settings › Privacy & Security.

# Fleece 2.0.3

Fleece now shares one theme with the other webhookstudios apps.

- **Apply to all apps:** the theme picker has a new switch, on by default. Pick a theme in any webhookstudios app and every app that follows it changes too, even ones that are already open. Turn it off and Fleece keeps its own look.
- **Grove's Appearance page** sets the theme for all your apps at once and shows which ones follow it. **Manage in Grove** opens it.
- **Themes fold away:** the themes sit under a header that shows the one you're using, like **Themes · Ember**, and stay closed until you open it.
- **Dark-only and light-only themes** now say so ("Ember is a dark theme") instead of showing System, Light and Dark buttons.
- Updating doesn't change your look: if Fleece had a theme of its own, it keeps it. An app you open for the first time starts in the theme you already picked.

## Installing

| System | File |
| --- | --- |
| Linux (Ubuntu 22.04 or newer) | `fleece_2.0.3_amd64.deb` |
| Windows 10 and 11 | `Fleece-2.0.3-windows-x64-setup.exe` |
| Mac | `Fleece-2.0.3-mac-universal.dmg` |

The Windows and Mac files aren't signed with a paid certificate. On Windows choose **More info**, then **Run anyway**. On a Mac, open the app once, then choose **Open Anyway** under System Settings › Privacy & Security.

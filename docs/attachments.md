# Attachments

A photo of a board taken at work, a screenshot of an error, a log, a PDF,
a short video: the panel attaches files to a prompt, from the phone or
the desk, and Claude opens them on the machine its session runs on. The
microphone dictates a prompt instead of typing it. The other way round,
the pictures Claude looks at and the files it shows you are in the chat.

1. [Attaching](#1-attaching)
2. [What Claude gets](#2-what-claude-gets)
3. [Photos are made smaller](#3-photos-are-made-smaller)
4. [Files: what is kept, and for how long](#4-files-what-is-kept-and-for-how-long)
5. [How it works](#5-how-it-works)
6. [Turning it off, and the bounds](#6-turning-it-off-and-the-bounds)
7. [Dictation](#7-dictation)
8. [Recordings and videos](#8-recordings-and-videos)
9. [What Claude looks at and shows](#9-what-claude-looks-at-and-shows)
10. [Not yet](#10-not-yet)

## 1. Attaching

In a session's message field, and in the sheet that starts a session:

- **+ › Photo or file** picks one or several (ten at most per prompt);
- **+ › Take a photo** opens the camera, on a phone or a tablet;
- **paste** a copied screenshot or file into the field (`Ctrl v`);
- **drop** files on the field.

Each file shows above the buttons with its size while it uploads; the ✕
cancels an upload or takes the file out again (and off the hub). Send
waits for the uploads. A prompt may be nothing but its files. Uploaded
files of a prompt you have not sent yet survive a reload on that device.

In the chat a prompt's pictures show as thumbnails that open large,
recordings and videos get the panel's players (below), anything
else a chip to download. A recording in the field's row of files has a
round button that plays it, so you can hear what you attached before you
send it; its ring fills as it plays.

**Both players** share their controls. Where the playback is shows on
the seek bar: a click, a tap or a sideways drag moves it, as do the
arrows (5 seconds), Page Up and Page Down (a tenth), Home and End once
the bar has the focus; the time under the mouse shows above it, and a
finger moving up or down over it scrolls the page. The speed is picked from a
list, 0.5× to 2×. The speaker turns the sound off
(`m`), and with a mouse a slider above it sets the volume, which the
device keeps; on a phone its own buttons do. The speed and the sound are
the page's, the same in every player. **Loop** starts over at the end,
and its two green ends drag inwards to loop a part. Nothing plays by
itself in the chat, and starting one pauses any other of the page; a
phone's lock screen shows the name and takes play, pause and skip.
`Space` plays and pauses once the player has been clicked.

**A recording's** seek bar is the picture of its sound. Drag the mouse
over a part of it to loop that part; a click outside the part lets it go.
The arrow beside its length downloads the file.

**A video's** controls lie over the picture and fade while it plays; the
mouse, a tap or a key brings them back. A click on the picture plays and
pauses, a double click or `f` fills the screen (on an iPhone with Apple's
own player: Safari allows no other there), and the ⋮ menu has the loop,
picture in picture (where the browser can) and the download. Paused, the
two buttons beside Play, or `,` and `.`, go one frame back and on.

**Put this frame in your message**, the picture button of a video in a
session's chat, takes the frame shown and attaches it to the message you
are writing, named after the moment (`cart-e2e-at-0m12.4s.jpg`). Claude
cannot watch a video, so this is how you show it the exact moment you
mean. Nothing is sent until you send the message.

Nothing is fetched of a file until its player is on the screen.
The picture of its sound is made of the whole file, so only of a
recording up to 8 MB and 5 minutes, or up to 1 MB when it does not say
how long it is (as one recorded in a browser often does); any other
gets a plain bar and plays the same.

When a file does not play the player says why: the hub no longer
has it or its link ran out (reload the page), the hub cannot be reached,
or the browser cannot play that kind of file (with a link to download
it). Its button then tries again. A link lasts six hours; when the page
already holds a newer one (Files fetches its list again after Keep or
Delete, or when the phone wakes it; the chat asks for one when a link
fails), the player goes on with it quietly, from where it was.

## 2. What Claude gets

Claude Code takes text from the panel and nothing else, so the prompt
names each file where Claude's own tools find it:

```text
What is on this board?

[Attached image: /home/you/.local/state/ccdash/attachments/3e2b…/board.jpg]
```

| Kind                           | What Claude does with it                                                                     |
| ------------------------------ | -------------------------------------------------------------------------------------------- |
| picture (JPEG, PNG, GIF, WebP) | sees it, by reading the file                                                                 |
| PDF, text, code                | reads it                                                                                     |
| sound, video                   | cannot hear or watch: it gets the words and still frames ([below](#8-recordings-and-videos)) |
| anything else                  | opens it with whatever tool fits, if one does                                                |

The kind is read from the file's first bytes, never from its name: an SVG
or a page is text to ccdash, so it is never drawn in the panel.

When a file cannot be put on the session's machine (the hub cannot be
reached from there, the file's time on the hub ran out), the prompt still
goes out, with a line saying so in the file's place; Claude tells you, and
the chat marks the file.

## 3. Photos are made smaller

A phone photo is 12 megapixels and 4 to 8 MB; Claude scales every picture
down to 2576 pixels on its long side (1568 on models before Claude 4.7)
before it looks. So the panel does that first, in the browser: about half
a megabyte goes over mobile data instead, nothing Claude would have seen
is lost, and the photo's place and device data stay behind.

Settings › Composer › Attachments turns this off or picks 1568 px; **+ ›
Photos in full size** is the same switch. For fine print send the photo
in full and ask Claude to crop: it can cut a region out of the original
with its tools and read that. Screenshots that are small already go as
they are, and a GIF keeps its frames.

## 4. Files: what is kept, and for how long

**Files** in the rail lists everything attached, and what Claude
[showed](#9-what-claude-looks-at-and-shows), while it is on the hub:
the picture or the kind, the session it came from, the size, whether a
machine ever fetched it, and when the hub drops it. The row above the
list narrows it to one kind (Pictures, Sound, Video, Other) and to the
names with what you type in them; both are in the address, so a link or
a reload opens the list as you left it.

A recording plays in its tile, with the player described in
[Attaching](#1-attaching); Keep or Delete on another file does not
interrupt it.

A click or a tap on a picture or a video opens it over the page, as
large as the window allows; a video plays. The arrows at its sides, the
Left and Right keys or a swipe go to the previous and the next of the
pictures and videos the list shows, and stop at its ends. Escape, the
cross, a click beside the file or the browser's Back close it, and you
are where you were in the list. **Download** and **Open in a new tab**
are at its top; Ctrl with a click or the middle button still opens a
file in a tab of its own, as a click on any other file does.

- A file is dropped 30 days after its upload (Settings › Composer ›
  Attachments, "Files are dropped after").
- All files together may take 5 GB (`quota_mb`); when the store is full,
  the oldest ones go first.
- **Keep** pins a file past both; **Delete** takes it away now.

Dropping a file loses little: once Claude read a picture it is part of
that conversation, on the session's machine. A session's machine keeps
the files it fetched for 7 days after their last use
(`[attachments] keep_days` in its collector's configuration).

## 5. How it works

In order:

- The panel uploads the file to the hub (`POST /api/v1/attachments`,
  the body streamed to disk under `attachments.dir`) and gets an id.
- The prompt goes out with a marker per file, `[ccdash-attachment <id>]`.
- The collector of the session's machine sees the marker when it
  delivers the prompt (through the channel, as a new session's first
  prompt, or as a note with the next prompt), fetches the file with its
  machine's token into `~/.local/state/ccdash/attachments/<id>/`, and
  puts the line with that path in the marker's place.
- Claude reads the file. Reading outside a session's own directory
  needs a permission: the Home Manager module adds the rule for that
  directory (`services.ccdash.claudeCode.attachments.enable`), and
  sessions started from the panel carry it in their settings.

A session that moves to another machine gets its later attachments
there; the hub's copy is the one that counts.

## 6. Turning it off, and the bounds

On the hub (`services.ccdash-hub.attachments` in the NixOS module, or
`[attachments]` in its configuration):

| Key              | Default                             | Is                                                       |
| ---------------- | ----------------------------------- | -------------------------------------------------------- |
| `enable`         | `true`                              | off: no attaching in the panel, no Files area            |
| `dir`            | `attachments/` next to the database | where the files are                                      |
| `max_image_mb`   | `25`                                | the largest picture                                      |
| `max_audio_mb`   | `50`                                | the largest sound recording                              |
| `max_video_mb`   | `300`                               | the largest video                                        |
| `max_file_mb`    | `50`                                | the largest file of another kind                         |
| `quota_mb`       | `5120`                              | all files together; `0`: no quota                        |
| `retention_days` | `30`                                | the first value of the setting "Files are dropped after" |

`retention_days` is read once, when a hub that has the setting first
starts; from then on the setting counts. The NixOS module sizes nginx's
body limit for the uploads from the largest of the four caps.

On a workstation (`services.ccdash.settings.attachments`, or
`[attachments]` in the collector's configuration):

| Key         | Default                                    | Is                                                    |
| ----------- | ------------------------------------------ | ----------------------------------------------------- |
| `enable`    | `true`                                     | off: this machine fetches nothing, the panel says so  |
| `dir`       | `attachments/` in ccdash's state directory | where fetched files go                                |
| `keep_days` | `7`                                        | a fetched file unused this long is dropped; `0`: kept |

A machine fetches only when its collector has a token for the hub
(`hub.token_file`).

## 7. Dictation

The microphone in a message field (`Ctrl Shift d`, or **+ › Dictate**)
records; **Done** sends the recording to a machine that puts it into
words, and the words land at the cursor for you to read over, correct and
send. Nothing is sent by itself. **Cancel** throws the recording away. A
recording stops by itself after ten minutes, and it is not kept: the hub
drops it once the words are back.

The words are made on a workstation, by
[whisper.cpp](https://github.com/ggml-org/whisper.cpp), on your own
hardware: nothing goes to a service. One machine has to offer it:

```nix
services.ccdash.transcribe = {
  enable = true;
  language = "auto"; # or "cs", "en": steadier on short sentences
};
```

That fetches the `small` model (466 MB, many languages; a sentence takes
a few seconds on a desktop's processor) and sets `[transcribe] command`.
`transcribe.model` takes another model file, `transcribe.extraArgs` more
arguments for `whisper-cli`; without the module, set the command
yourself: it gets the recording's path as `{file}` and prints the words.

The panel asks the session's own machine when it can, else any connected
one that can; Settings › Composer names one for good, for this device. The
microphone needs the panel opened over https (or on localhost), and the
browser asks once for it.

## 8. Recordings and videos

Claude cannot hear or watch, so the session's machine makes something it
can read, once, when the prompt is delivered:

- of a **video**, still frames spread evenly from its start to its end
  (12 by default, at most 1568 pixels on the long side), with
  `services.ccdash.video.enable` (ffmpeg);
- of a **video or a sound recording**, the words said in it, in a text
  file, with `services.ccdash.transcribe.enable`.

The prompt names both under the file's own line, and Claude reads the
frames it needs:

```text
[Attached video, which you cannot watch: /…/attachments/3e2b…/clip.mp4]
[Frames of 3e2b…: 12 stills, one every 3.5 s from its start to its end, are in /…/3e2b…/derived/frames/ as 001.jpg to 012.jpg. Read the ones you need.]
[Transcript of 3e2b…: what is said in it is in /…/3e2b…/derived/transcript.txt]
```

The chat shows the video or the recording with a player and a line with
what Claude got. When a machine has neither tool, or one fails, the
prompt says that instead, so Claude does not guess at a file it cannot
open. A long video takes a while to cut and to put into words: the prompt
goes out when that is done, and the chat shows it as sent meanwhile.

| Key                       | Default      | Is                                                    |
| ------------------------- | ------------ | ----------------------------------------------------- |
| `transcribe.command`      | `[]` (off)   | prints what is said in `{file}`                       |
| `transcribe.timeout_secs` | `300`        | the command is stopped after this long                |
| `transcribe.attachments`  | `true`       | attached recordings and videos get their words too    |
| `video.ffmpeg`            | `""` (off)   | the `ffmpeg` to cut frames with (`ffprobe` beside it) |
| `video.frames`, `.edge`   | `12`, `1568` | how many frames, and their longest side in pixels     |
| `video.timeout_secs`      | `300`        | cutting is stopped after this long                    |

## 9. What Claude looks at and shows

**What it looks at** shows by itself: when Claude reads a picture, or a
tool gives it one (a browser's screenshot), the chat has it as a
thumbnail under the steps it belongs to. A click opens it over the page,
and the arrows go through the chat's other pictures and videos. It is the
picture as Claude got it: Claude Code makes a large one smaller first. A
subagent's pictures are left out; its steps are where
[you look into it](panel.md#looking-into-a-subagent).

**What it shows** is a card of its own, with Claude's words about it: a
picture large, a video or a sound with its player, the first lines of a
text, anything else to download. Claude does it with the plugin's
`file_show` tool (`path`, and a `caption` if it likes), and every session
is told the tool is there; ask for it in your own words:

```text
Record the bug as a short video and show it to me.
```

A file sent with Claude Code's own `SendUserFile` becomes the same card.
An HTML page is a [report](reports.md) instead.

What is shown is in **Files** too; what Claude only looked at is not
listed there, the page says how many there are. Both take room under the
same quota and go after the same number of days, and when the store is
full the pictures Claude only looked at go before anything else.

| Setting (Settings › Composer › Attachments) | Default | Is                                                                                                                             |
| ------------------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------ |
| Keep the pictures Claude looks at           | on      | off: they stay on the machine. Also per workspace and per project, on the project's own Settings tab. `file_show` works anyway |
| Files are dropped after                     | 30 days | for every file not marked Keep; `0`: until the quota or you remove it                                                          |

How a picture gets there: the hook that reports the tool call takes it
out of the call's result into `media/` in ccdash's state directory
(readable by you alone), and the collector sends it to the hub
(`PUT /attachments/-/put/<id>`) and deletes it. With the hub away it
waits there, up to 7 days and 256 MiB. The file is never opened again
from its path, so a screenshot written over a second later is still the
one Claude saw. `file_show` sends the file itself while Claude waits, and
tells Claude when that did not work: no such file, too large, the hub
away.

In a private chat both show while it runs and are deleted with it.

## 10. Not yet

- Recording a voice message or a video inside the panel as an attachment:
  the phone's own camera and recorder do it through **Photo or file**.
- Attaching a file again from Files, and the phone's Share sheet.

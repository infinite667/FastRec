# Review checklist

For every change, before the pull request. Best done by an AI agent or person
who did not write it. Every point comes from a real bug or a rule of the app.

## How

1. Read the whole diff, and the code around each change.
2. For each point below that applies, look for a case that breaks it.
3. Check that a finding is real: name the input or the steps, and what goes
   wrong. Leave out guesses and style.
4. Try the change in the real app when it can be seen or heard.

## Settings and updates

- Load settings from the last release, also with keys missing. Clips must look
  and sound the same after the update.
- Update with the window open, while something is saved, and while recording.
- An update that fails half way leaves a FastRec that works.

## Recording and sound

- No sound is on two tracks, and nothing that is left out is recorded.
- What was recorded before a setting changed is still right afterwards.
- No game, a game that is silent, a game that closes, the desktop.
- Apps that play on another output than the game, such as a headset.
- Recordings of many hours, and a drive that is full.

## Programs and timing

- Recognise a running program by its id. The name also fits a new one.
- Windows lists a program for a moment after its end.
- What if two things happen at once, or in the other order?
- No long work under the core lock, and none in the window.

## Files

- Write beside the old file, then swap. A power cut must not lose a clip.
- Folders with letters like ö or 原, long paths, files another program holds.
- Never delete a clip without the Trash.

## Window

- What is kept to draw faster is made anew when anything it depends on changes.
- Empty lists, very long names, all three languages.

## Virus scanners

- No command-line tools such as `schtasks`, `taskkill` or `powershell`, and
  no program ends another one. Setup has the only exception: the task of versions
  up to 2.5.1, which it removes after asking.
- Nothing asks for administrator rights.
- What is typed is never read, no hooks and no raw input. Hotkeys come from Windows
  (`hotkeys`); only push to talk and, in games, `game_keys` look at their own keys.
- The recorder only records: no tasks, startup entries, file associations or
  folder rights in there. Setup or the window does that, and only what somebody
  needs.
- Setup is a plain Inno Setup one. Nothing in it is packed again, encrypted or
  hidden.

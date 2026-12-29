# Privacy

Everything FastRec records stays on your PC. There is no account, no tracking and
no statistics, and no clip is ever uploaded.

FastRec goes online for two things. While its window is open, it asks GitHub
whether there is a new version, and it downloads and installs that version, unless
you turn off "Install updates by itself" in Settings > About. And if you choose to download more languages for Copy text, it gets the
free PaddleOCR models (about 90 MB) from [Hugging Face](https://huggingface.co/privacy) once.
Reading text then happens on your PC; your screen is never sent anywhere. As with
every website, both see your IP address then. See
[GitHub's privacy statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement).

If you turn on "Show activity on Discord", FastRec tells the Discord app on your PC
which game you are playing. Discord shows it on your profile.

FastRec does not read what you type. It registers your hotkeys with Windows, and
Windows tells it when one of them is pressed. Some games keep Windows from doing
that, so while a game is in front FastRec also checks whether one of your hotkeys is
held down, and no other key but Ctrl, Alt, Shift and Windows together with it. If you
turn on push to talk, it checks that one key while the microphone is recorded.

The seconds before a clip wait in memory and in temporary files in the folder of its settings.
Windows deletes those by itself, also after a crash.

"Test your sound" keeps six seconds of your microphone and your PC in memory until you
stop it. They are never written to a file.

## Reports

When you press **Report a problem** (or agree after a crash), FastRec saves the
last 7 days of its log as `fastrec-report.txt` on your PC and opens a new issue on
GitHub in your browser, with what you wrote, your version, Windows and graphics
card filled in. FastRec sends nothing by itself: you see the page before you post
it, and you decide whether to add the file. Issues on GitHub are public.

The log says what FastRec did: versions, your graphics card, your settings and
errors. Your Windows user name, your user folder and the names of your clips
are taken out first. **View log** shows all of it.

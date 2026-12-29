# Releasing

1. Raise `version` in `Cargo.toml`.
2. Write `RELEASE_NOTES.md` as described below, and what people will notice in
   `NEWS` in `src/bin/fastrec/ui/pages/whats_new.rs` (shown once after the update).
3. Run `tools/check.ps1`.
4. Run the workflow "Build & Publish Release" on the branch, with a tag such as
   `v2.1.0`. It makes Setup, puts it into a draft release with its checksums,
   and, if the repo has a key for it (secret `VT_API_KEY`), VirusTotal scans it
   and the programs it installs. Do not push the tag
   yourself: publishing the draft makes it.
5. Look at the summary of that workflow run: it has a result for Setup,
   `fastrec.exe`, `fastrec-recorder.exe`, `FastRec-Codecs.dll` and `unins000.exe`,
   which removes FastRec.
   If VirusTotal found something, scan it again with the workflow "Scan a
   release with VirusTotal". If only Microsoft flags a file, report it as below
   and scan the same file again after its answer. To change only Setup, run the
   build again with the number of the earlier run: it takes the programs of that
   one, so the scanners still know them. A build that was never published can be
   replaced under the same version number, a published one cannot.
6. Publish the draft on GitHub. With a key, only once a scan is done and you have
   seen its result. A run that failed has not scanned it. The published file is the
   one that was scanned.
7. Check that `releases/latest/download/FastRec-Setup-x64.exe` can be
   downloaded. The app looks there for updates, which needs a public repo.

## False positives

Defender on a PC can flag an installed program although VirusTotal finds nothing.
Report that very file, not only Setup, as a software developer on
https://www.microsoft.com/en-us/wdsi/filesubmission. The programs are kept for
90 days as `programs-<tag>` in the workflow run that built the release. Do not
build it again meanwhile: the answer is only about that one file. The addresses
of the other scanners: https://docs.virustotal.com/docs/false-positive-contacts

## Release notes

Short and plain, like the patch notes of any other app.

- Start with one short sentence, such as "New audio settings and bug fixes."
- Then `### New`, `### Improved` and `### Fixed`. Leave out what is empty.
- One short line for each point: "Volume control for each app". No full stop, no
  bold names, no explanations.
- Use the words people search for: "False positives on VirusTotal".
- At most about five points in each part. Small things go into one that
  says where: "UI improvements in Audio and Games settings".
- Keep the line starting with `**To install`.

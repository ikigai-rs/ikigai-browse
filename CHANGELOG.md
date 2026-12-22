# Changelog

## 0.25.2

- A pull request whose diff holds binary bytes renders again instead of being refused whole ("returned a non-UTF-8 diff"). A file whose changes are not UTF-8, or hold a NUL, keeps its header lines and shows "Binary content, not shown: path" in place of its content; every other file's diff is unchanged. A control character other than tab and newline, such as ESC in a text file, is shown escaped (`\x1b`) on every face. The PR explanation and review never send binary content to a model: the prompt names the file and says its content was left out. A diff without such bytes keeps exactly its text and content hash, so no annotation drifts (ledger #5208).

## 0.25.1

- The repository pull request page can now reach older pull requests. A "Show more pull requests" button after the last row asks for twice as many, and the page says how many it is showing and when more are available. Past GitHub's 1,000-result search window, it says older pull requests may exist (ledger #4853).
- The directory pull request listing states the window it searches: how many recent commits touching the path, and how many recently updated open pull requests.

## 0.25.0

- Moved to ikigai-core 0.5.7, which enables clean reuse by default, and updated the related ikigai dependencies to their core 0.5 releases.

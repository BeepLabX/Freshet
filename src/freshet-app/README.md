# Freshet 2.0 app

The Slint app over the Rust core: updates, history, hidden and settings screens, the review dialog and the update queue.

```
cargo run -p freshet                 # the real app: runs winget on this PC
cargo run -p freshet -- --preview    # sample data in a temp folder; winget is never run
cargo run -p freshet --features verify -- --preview --theme dark --drive upgrade --snapshot shot.png
```

`--preview` keeps settings and history in a throwaway folder and swaps winget for a fake that installs nothing, so the whole queue can be exercised safely. CI takes its screenshots and accessibility dump this way.

Slint's software renderer is used: on the CI runner it started faster and used about a quarter of the memory of the Skia build.

The C# 1.x source in `src/Freshet` stays until the 2.0 full release, for comparison and compatibility checks only; see the main README.

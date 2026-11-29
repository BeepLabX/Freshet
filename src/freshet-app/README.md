# Freshet 2.0 (Rust, in progress)

Slint prototype of the updates screen on mock data. It runs no winget command and installs nothing.

```
cargo run -p freshet
cargo run -p freshet --features verify -- --theme dark --snapshot shot.png
```

Slint's software renderer is used: on the CI runner it started faster and used about a quarter of the memory of the Skia build.

The C# 1.x app in `src/Freshet` stays the shipping version until 2.0 passes its checks.

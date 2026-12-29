# jpeg-encoder, empty

`moq-video`, which `crates/video` uses to capture and encode, cannot be built without
[jpeg-encoder](https://crates.io/crates/jpeg-encoder) 0.7: it makes the thumbnails of a server, which we
never ask for. Part of that crate is under the IJG licence, which `deny.toml` does not allow.

So this one takes its place, by `[patch.crates-io]` in the `Cargo.toml` of the workspace. Nothing comes
from the original: only the two names that `moq-video` calls are there, and they always fail.

To be removed when `moq-video` lets thumbnails be left out, or when we no longer use it. A new version of
`moq-video` that asks for another version of `jpeg-encoder` fails to build until this number follows.

pub struct Awake;

impl Awake {
    pub fn keep(_: String, _: &tokio::runtime::Handle) -> Self {
        Self
    }
}

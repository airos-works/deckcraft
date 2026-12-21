pub type PrintFn = Box<dyn FnMut(&str, Vec<u8>) -> std::sync::mpsc::Receiver<Result<String, String>>>;

/// The browser-owned connection to the presenter window.
#[derive(Default)]
pub struct Services {
    pub print: Option<PrintFn>,
    /// Presenter popup link; absent on native hosts.
    pub presenter: Option<Box<dyn craft::web_host::link::WindowLink>>,
}

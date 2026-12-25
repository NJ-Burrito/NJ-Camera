#[cfg(windows)]
mod pattern;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vcam: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("vcam is Windows only");
}

#[cfg(windows)]
const USAGE: &str = "usage: vcam install [dll] | uninstall | start [WxH@FPS ...] | stop | status
       vcam filter install <64-bit dll> <32-bit dll> [--trial] | filter uninstall --trial
       vcam test-pattern [WxH@FPS ...] [--fit fill|letterbox] [--seconds N] [--filter-only]
One format per camera, at most three; the first is also the size being fed.";

#[cfg(windows)]
fn run() -> Result<(), String> {
    use vcam_host::Fit;
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_default();
    if command == "filter" {
        return filter(args.collect());
    }
    let mut filter_only = false;
    let (mut formats, mut fit, mut seconds) = (Vec::new(), Fit::Fill, None);
    let mut file = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fit" => {
                fit = match args.next().as_deref() {
                    Some("fill") => Fit::Fill,
                    Some("letterbox") => Fit::Letterbox,
                    _ => return Err(USAGE.into()),
                }
            }
            "--filter-only" => filter_only = true,
            "--seconds" => {
                let n = args.next().and_then(|v| v.parse::<u64>().ok());
                seconds = Some(n.ok_or(USAGE)?);
            }
            other if command == "install" => file = Some(std::path::PathBuf::from(other)),
            other => formats.push(parse(other).ok_or(USAGE)?),
        }
    }
    if formats.is_empty() {
        formats.push(vcam_host::Format::DEFAULT);
    }
    match command.as_str() {
        "install" => {
            let dll = match file {
                Some(file) => file,
                None => std::env::current_exe()
                    .map_err(|e| e.to_string())?
                    .with_file_name("vcam_source.dll"),
            };
            vcam_host::install(&dll)
        }
        "uninstall" => vcam_host::uninstall(),
        "start" => vcam_host::start(&formats),
        "stop" => vcam_host::stop(),
        "status" => {
            println!("{:?}", vcam_host::status()?);
            Ok(())
        }
        "test-pattern" => pattern::run(&formats, fit, seconds, filter_only),
        _ => Err(USAGE.into()),
    }
}

#[cfg(windows)]
fn filter(args: Vec<String>) -> Result<(), String> {
    let trial = args.iter().any(|a| a == "--trial");
    let args: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|a| *a != "--trial")
        .collect();
    match (args.as_slice(), trial) {
        (["install", x64, x86], false) => vcam_host::install_filter(x64.as_ref(), x86.as_ref()),
        (["install", x64, x86], true) => {
            vcam_host::install_filter_trial(x64.as_ref(), x86.as_ref())
        }
        (["uninstall"], true) => vcam_host::uninstall_filter_trial(),
        _ => Err(USAGE.into()),
    }
}

#[cfg(windows)]
fn parse(text: &str) -> Option<vcam_host::Format> {
    let (size, fps) = text.split_once('@').unwrap_or((text, "30"));
    let (width, height) = size.split_once('x')?;
    let format =
        vcam_host::Format::new(width.parse().ok()?, height.parse().ok()?, fps.parse().ok()?);
    format.is_valid().then_some(format)
}

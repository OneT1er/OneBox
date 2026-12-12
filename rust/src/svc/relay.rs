use onebox::{
    collector::Collector,
    transport::Pipe,
    wire::{self, Message},
};
use std::{
    io::{self, Write},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use windows::Win32::System::Pipes::PeekNamedPipe;

pub fn connected(pipe: &Pipe) -> bool {
    if pipe
        .cancelled
        .as_ref()
        .is_some_and(|stop| stop.load(Ordering::Acquire))
    {
        return false;
    }
    unsafe { PeekNamedPipe(pipe.handle(), None, 0, None, None, None).is_ok() }
}

pub fn run(request: Message, pipe: &mut Pipe) -> io::Result<()> {
    let collector = match Collector::start(request.clone()) {
        Ok(c) => c,
        Err(_) => {
            return pipe.write_all(&wire::encode(
                &request.fail(11, "Hardware helper unavailable."),
            )?);
        }
    };
    while let Some(sample) =
        collector.next_while(Instant::now() + Duration::from_secs(75), || connected(pipe))?
    {
        pipe.deadline = Instant::now() + Duration::from_secs(5);
        pipe.write_all(&wire::encode(&request.reply(sample))?)?;
    }
    Ok(())
}

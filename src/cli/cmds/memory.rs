use std::path::Path;

use crate::cli::{MemoryAction, MemoryArgs, Presenter, RuntimeConfig};
use crate::core::{Memory, PersistenceError};
use crate::persistence::NextCmdMemory;

pub async fn run(args: MemoryArgs, config: &RuntimeConfig) {
    let mut memory = NextCmdMemory::new(&config.memory_root);

    let result = match args.action {
        MemoryAction::Init => init(&mut memory, &config.cwd),
        MemoryAction::Delete => delete(&mut memory, &config.cwd),
        MemoryAction::Clear => clear(&mut memory, &config.cwd),
        MemoryAction::Show => show(&mut memory, &config.cwd),
        MemoryAction::MarkUsed { cmd } => mark_used(&mut memory, &config.cwd, &cmd),
    };

    if let Err(e) = result {
        Presenter::render_error(e.to_string());
        std::process::exit(1);
    }
}

fn init(memory: &mut NextCmdMemory, cwd: &Path) -> Result<(), PersistenceError> {
    memory.register(cwd)?;
    Presenter::render_memory_registered(cwd);
    Ok(())
}

fn delete(memory: &mut NextCmdMemory, cwd: &Path) -> Result<(), PersistenceError> {
    memory.unregister(cwd)?;
    Presenter::render_memory_deleted(cwd);
    Ok(())
}

fn clear(memory: &mut NextCmdMemory, cwd: &Path) -> Result<(), PersistenceError> {
    if !memory.load(cwd)? {
        Presenter::render_memory_unregistered();
        return Ok(());
    }
    memory.clear()?;
    Presenter::render_memory_cleared(cwd);
    Ok(())
}

fn show(memory: &mut NextCmdMemory, cwd: &Path) -> Result<(), PersistenceError> {
    if !memory.load(cwd)? {
        Presenter::render_memory_unregistered();
        return Ok(());
    }

    let conv = memory.current().expect("loaded");
    Presenter::render_memory_interactions(cwd, &conv.interactions);
    Ok(())
}

fn mark_used(memory: &mut NextCmdMemory, cwd: &Path, cmd: &str) -> Result<(), PersistenceError> {
    if !memory.load(cwd)? {
        return Ok(());
    }
    let _ = memory.mark_last_used(cmd)?;
    Ok(())
}

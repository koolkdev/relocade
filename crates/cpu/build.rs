use relocade_compiler::Program;
use relocade_x86::abi;
use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");

    // The interpreter needs a dispatcher before it can export its run function.
    // The CPU fills slot zero after linking, keeping guest transfers inside Wasm.
    let mut dispatch = Program::new();
    let run = dispatch.import_table(abi::INTERPRETER_RUN);
    abi::DISPATCH.define(&mut dispatch, move |body, ()| {
        body.tail_call_indirect(run, 0u32, &[])
    })?;
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(out.join("dispatch.wasm"), dispatch.compile()?)?;
    Ok(())
}

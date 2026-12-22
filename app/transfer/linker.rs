//! Linker shim: hands rustc's arguments to the bundled linker, unescaping its
//! response file. The program's icon and version stamp come from an object
//! file the build step writes, added to the link line here.

fn main() {
    let mut cmd = std::process::Command::new(env!("BUNDLED_LLD"));
    cmd.args(["-flavor", "gnu", "-m", "i386pep"]);
    for arg in std::env::args().skip(1) {
        if let Some(file) = arg.strip_prefix('@') {
            let data = std::fs::read_to_string(file).unwrap();
            for line in data.lines() {
                let mut chars = line.chars();
                let mut word = String::new();
                while let Some(c) = chars.next() {
                    word.push(if c == '\\' {
                        chars.next().unwrap_or(c)
                    } else {
                        c
                    });
                }
                cmd.arg(word);
            }
        } else {
            cmd.arg(arg);
        }
    }
    // The resource object is referenced from main.rs, so the linker keeps it.
    let object = env!("RES_OBJECT");
    if !object.is_empty() {
        cmd.arg(object);
    }
    std::process::exit(cmd.status().unwrap().code().unwrap_or(1));
}

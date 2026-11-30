# nuked-opl3

`nuked-opl3` is a small pure-Rust implementation of the
[Nuked-OPL3](https://github.com/nukeykt/Nuked-OPL3) Yamaha OPL3 emulator.

# Usage

Nuked-OPL3 is not a turn-key implementation of the OPL3 chip - functions such as the status register, timers and
interrupts are left as implementation details.

You can access the Nuked-compatible chip API via the `Opl3Chip` struct, if needed, but with the caveat that directly
writing registers to the chip core will prevent you from reading the OPL registers correctly.

If you intend to utilize `nuked-opl3` in an emulator, you will probably want to use the `Opl3Device` wrapper which provides
a full OPL3 implementation including the status registers and timers.

# Cargo Features

- `stereo-ext`: match Nuked-OPL3 built with `OPL_ENABLE_STEREOEXT=1`. This enables the stereo-extension register
  behavior (`0x105` bit 1 and `0xD0..0xD8` pan registers) and mirrors Nuked's compile-time default of disabling the
  channel-sample-delay quirk in that build.

# Credits

[Nuked-OPL3](https://github.com/nukeykt/Nuked-OPL3) is (C) 2013-2020 Nuke.YKT and licensed under LGPL 2.1

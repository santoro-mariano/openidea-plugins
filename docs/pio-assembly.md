# PIO Assembly

Open a Raspberry Pi `.pio` file to highlight instructions, directives, registers,
labels, constants, and comments. The plugin runs locally in OpenIDEA and
requests no extra permissions.

- After `set `, completion offers destinations. After `set x, `, it offers constants.
- After `jmp x-- `, completion includes labels from the current program.
  Go to Definition follows the same scope, even when two programs use the same label.
- Hover over an instruction to see what it does and how many cycles it takes
  with a literal delay. The count excludes stalls.
- Diagnostics flag duplicate symbols, unknown jump targets, invalid SET
  destinations, and some literal values that exceed the available bits.

The analyzer handles incomplete files. It leaves expression evaluation and
full instruction validation to your assembler. It skips embedded SDK blocks.

PIO Assembly requires plugin API 1.24 and was tested with OpenIDEA 0.1.61.

[Back to the plugin catalog](../README.md)

# Reverse-engineering toolkit

This page covers the tools used to learn how the original game works. Each one
answers a question about the game data or the game module. The answers then
go into `docs/notes/` and the engine.

**Repository rules (`AGENTS.md`).** Every output below stays in a scratch
folder outside the repository: a decompiler dump, Ghidra databases, raw bytes,
and addresses or offsets inside the game module. Only the conclusions are
committed: role names, constants and file offsets of the data formats. The
game folder is read-only.

## 1. Data tools built into the program

These are ordinary commands of `soul-reaver-remaster-rs`. They read
`BIGFILE.DAT` (or a module) and print text; nothing is written.

| Command | What it answers | Used for |
|---|---|---|
| `--level-objects --bigfile <DAT> --group <PREFIX>` | Every placed object of a level family, plus its per-instance parameter list (`params=command:args`) | Seeing how a given monster is set up in a given room |
| `--param-census --bigfile <DAT>` | All 6142 placed records: for each parameter command, how often it is used, which names carry it and its most common arguments | Finding which commands matter and their value ranges (`docs/notes/monster-params.md` §2) |
| `--flag-census --bigfile <DAT> [--name <NAME>]` | The placed records' flags word, per value and per name | Placed-flag research (`docs/notes/placed-flags.md`) |
| `--actor-census --bigfile <DAT>` | Every actor model, with one `variant` line per monster variant record (scale, sense radius, turn rate, behaviours, spectral byte) | Checking a guessed record layout against all models at once (`monster-params.md` §6) |
| `--object-info --bigfile <DAT> --entry <N> --actors` | One model's counts and actor block offset | Locating a record before reading it |
| `--pe-read --dll <MODULE> --va <HEX> [--count <N>]` | 8-byte words of the game module at a virtual address, mapped through its section table | Reading pointer tables that the decompiler shows only as one symbol, such as the monster state table of (entry, process) pairs |
| `--play --headless ... --input-script <SPEC>` | The engine's deterministic run, with the measured realm and health line | Checking a modelled rule against numbers |

**Typical loop for a data format:**
1. Read the code that consumes the record, in the decompiler dump (§2).
2. Write down the offsets it reads.
3. Make one of the commands above print those fields for every file.
4. Keep the layout only if every file gives sensible values. For example, the
   monster variant record was confirmed when only the spectral monsters
   carried the spectral byte and only the bosses the boss flag.

## 1b. The Python scripts (`tools/py/`)

These are the original research scripts. They came before the Rust commands
and are kept because they are quick to change while a format is still being
guessed. Each one is self-contained, reads the game read-only and takes its
paths as arguments. Run them with `python -I` (Python 3, standard library
only).

| Script | What it does | Rust equivalent |
|---|---|---|
| `level_params.py <DAT> <unit,unit or *> [--names a,b]` | Prints every placed object's per-instance parameter list, unit by unit, optionally only for some names. This is the script that found the `+0x30` list (`monster-params.md` §1). | `--level-objects` |
| `param_census.py <DAT>` | For every parameter command over the whole archive: uses, names and top argument lists, plus null, list and unterminated counts. It proved that all 729 lists decode. | `--param-census` |
| `monster_variants.py <DAT> [--dump]` | Finds every monster record (signature `0xACE00065` behind `+0x1C`) and prints its fields and variants. `--dump` adds hex dumps of the record and each variant, which is how the widened layout was matched (`monster-params.md` §6). | `--actor-census` variant lines |
| `pe_find_refs.py <module> va <hex-va> [context]` / `... string <text> [context]` | Lists every 8-byte word in the module equal to an address, or to the place a string is stored, with the words around it. It found the kind registry: searching one kind table's address shows the (model flags, table) pairs around it (`monster-params.md` §8). | none |
| `pe_va_read.py <module> <hex-va> [count]` | Reads 8-byte words of the game module at a virtual address through its section table. | `--pe-read` |

**How to extend.** Start a new layout guess as a Python script. Once a census
over the whole archive agrees, port it to a Rust command and keep both.
Every new script must state its usage, take its inputs as arguments and keep
its output outside the repository.

## 2. Decompiling the module with Ghidra (headless)

Ghidra 12 runs headless; the project lives outside the repository. Import and
analyse once, then run scripts against the saved analysis with
`-noanalysis -readOnly`:

```sh
analyzeHeadless <project-dir> <project-name> -import <game>/1/sr1.dll
analyzeHeadless <project-dir> <project-name> -process sr1.dll -noanalysis -readOnly \
    -scriptPath <scripts-dir> -postScript DumpAll.java <scratch>/all.c
```

Both scripts below are also files under `tools/ghidra/`; pass that folder as
`-scriptPath`.

### 2.1 `DumpAll.java`: every function to one text file

```java
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.program.model.listing.*;
import java.io.*;
public class DumpAll extends GhidraScript {
  public void run() throws Exception {
    PrintWriter w = new PrintWriter(new FileWriter(getScriptArgs()[0]));
    DecompInterface d = new DecompInterface();
    d.openProgram(currentProgram);
    FunctionIterator it = currentProgram.getFunctionManager().getFunctions(true);
    while (it.hasNext() && !monitor.isCancelled()) {
      Function f = it.next();
      DecompileResults r = d.decompileFunction(f, 60, monitor);
      w.println("//==== " + f.getName() + " @ " + f.getEntryPoint());
      if (r != null && r.decompileCompleted()) w.println(r.getDecompiledFunction().getC());
    }
    w.close();
  }
}
```

The dump is the working base: every later question is a `grep` over it.

### 2.2 `Refs.java`: who references an address

Give the output file first, then the addresses to look up.

```java
import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;
import java.io.*;
public class Refs extends GhidraScript {
  public void run() throws Exception {
    String[] args = getScriptArgs();
    PrintWriter w = new PrintWriter(new FileWriter(args[0]));
    for (int k = 1; k < args.length; k++) {
      w.println("== refs to " + args[k]);
      for (Reference r : getReferencesTo(toAddr(args[k]))) {
        Function f = getFunctionContaining(r.getFromAddress());
        w.println("  " + r.getFromAddress() + " " + r.getReferenceType()
            + " in " + (f == null ? "?" : f.getName()));
      }
    }
    w.close();
  }
}
```

Data references (not calls) to a function point at the tables that hold it.
This is how the monster kinds' function tables and their state override
lists were found.

### 2.3 Shell helpers over the dump

```sh
# Print one function's body: show <hex-without-FUN_>
show(){ n=$(grep -n "^//==== FUN_$1 " all.c | cut -d: -f1)
        e=$(awk -v s=$n 'NR>s && /^\/\/==== FUN_/ {print NR; exit}' all.c)
        sed -n "$((n+1)),$((e-1))p" all.c; }

# Which function contains line N of the dump
enclosing(){ awk -v n=$1 'NR<=n && /^\/\/==== FUN_/ {x=$2} END{print x}' all.c; }

# Every caller of a function, with the calling line
callers(){ for l in $(grep -n "FUN_$1(" all.c | cut -d: -f1); do
             echo "$l $(enclosing $l): $(sed -n ${l}p all.c | sed 's/^ *//')"; done; }

# How often each constant is passed to a function (e.g. a state switch)
grep -o "FUN_<hex>(param_1,[0-9a-fx]*)" all.c | sort | uniq -c
```

**Recipes that produced the current notes:**
- **A global.** Grep its `DAT_` name for writes (`DAT_x = `) and reads, and
  name it by what the writers store. That is how `morph_type` was told apart
  from a save flag.
- **A field of a runtime record.** Grep `+ 0x<offset>)` together with the base
  pointer's offset (e.g. `+ 0x2c0)` for the monster AI block).
- **A state table.** Find the lookup function, which returns
  `&TABLE + state * 2`. Read the table with `--pe-read`, then measure each
  function's size in the dump.
- **A file layout.** The module is 64-bit, while the data files keep the
  original 32-bit layout. Map a runtime offset back to the file by removing
  4 bytes per preceding pointer, then confirm with a census command (§1).

## 3. Checklist before committing a finding

- [ ] The note says how it was established, and marks each claim CONFIRMED,
      INFERRED or UNKNOWN.
- [ ] No address, listing, decompiled body or game byte is in the diff.
- [ ] A census over the whole archive agrees, or the exceptions are listed.
- [ ] `cargo test` passes and the headless digests are unchanged, or the
      change is explained.

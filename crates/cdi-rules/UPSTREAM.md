# CrystalDiskInfo

`upstream/` is from CrystalDiskInfo (<https://github.com/hiyohiyo/CrystalDiskInfo>), at the commit in `upstream/COMMIT`,
Copyright (c) 2008-2023 hiyohiyo, under the MIT License (`upstream/LICENSE.txt`). Do not edit it.

- `rules.inc`: whole functions of `AtaSmart.cpp`, as they are there. They say which maker's SSD it is and what its attributes
  mean. Nothing of how CrystalDiskInfo asks a disk is taken, and nothing of its verdict.
- `AtaSmart.h` and the headers it needs.
- `names.txt` and `names-en.txt`: what the attributes are called, from `Language/Simplified Chinese.lang` and
  `Language/English.lang`.

`src/mfc.h` stands in for the little of MFC they use, and `src/shim.cpp` calls them.

Whoever gets a program with this in it gets the licence too: the plug-in's `LICENSE-CrystalDiskInfo`.

## Where it contradicts itself

Seen in 9.9.6. `upstream/` stays as it is: `src/shim.cpp` mends the first three, and each has a sample. When a newer version has
mended one itself, take it out there.

- Corsair Performance Pro with a firmware before 1.059 counts in ten minutes, but the rule looks for a name in small letters
  after the model was put in capitals. A firmware that is no number is not taken for an old one.
- The NAND writes of F5 (Micron MU03, Kingston, Silicon Motion, SCY) lose what is above 32 bits before they are divided.
- SanDisk Z400S 2.5 is to be read as Dell's, but the rule for Z400 comes before it and reads its life otherwise. Which one is
  right nobody here can tell, so its life is not known.
- SanDisk iSSD P4 has a rule that is never reached, as that for SSD P4 comes first and gives no life. That stands: nobody has
  seen what the other rule says of a real one.

`names.txt` has two names for some numbers of one maker. The first is taken, as CrystalDiskInfo does (`tests/samples.rs`).

## A newer version

1. `sh crates/cdi-rules/upstream.sh <checkout of CrystalDiskInfo>` shows how the rules differ, and which other functions of
   `AtaSmart.cpp` changed. When the rules are the same, there is nothing to do.
2. With `--copy` it takes the new ones. A function it does not know yet does not compile: add its name to the script when it
   is one of the rules.
3. `CDI_SAMPLES=write cargo test -p cdi-rules` writes what the rules now say into `samples.txt`. `git diff` then shows which
   disk has another number. Look at each: what is not right stays as it was, and the old commit with it.
4. Add samples for the disks that are new.

The samples are made up after the attributes each maker is known to have, except where it says so. They show what changed, not
that a number is right.

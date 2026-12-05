# Add-on: functional

This add-on adds rules for the code to the Code part of the domain pack when the setup names it in `packs.addons`.

- Pure core with effects at the edge: decisions are pure functions of their inputs; reading, writing and running programs stay in a thin outer layer.
- Immutable data first: build a new value instead of changing one; mutate only where a measured need says so.
- Parse, don't validate: turn raw input into a type that cannot hold a bad value once, at the edge, and pass that type on.
- Newtypes: a name, a path or a count that means something gets its own type, so two of them cannot be swapped.
- Total functions: every input has an output; a missing case is a value in the type, not a crash.
- Errors as values: a failure is returned and matched by the caller; an exception is for a bug.
- Every case matched: a match names each variant, so a new variant breaks the build where it is not handled.

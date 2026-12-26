# Add-on: functional

More rules for the Code part of the domain pack.

- Pure core with effects at the edge: decisions are pure functions; reading, writing and running programs stay in a thin outer layer.
- Immutable data first: mutate only for a measured need.
- Parse, don't validate: raw input becomes a type that cannot hold a bad value, once, at the edge.
- Newtypes: a name, a path or a count that means something gets its own type.
- Total functions: a missing case is a value in the type, not a crash.
- Errors as values: an exception is for a bug.
- Every case matched: name each variant, so that a new one breaks the build where it is not handled.

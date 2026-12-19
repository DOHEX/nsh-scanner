# An unstyled container, with a `ScanArea` part for the part read

`ScannerView` is a container: the camera fills it, and its children are laid out over it in the points codes are
placed in. The part read is wherever a `ScanArea` child is laid out, measured by the library, rather than a
`scanArea` prop of fractions: the app sizes its frame with classes (`aspect-square w-[72%]`, other classes in
landscape) and the region follows, with no geometry in the app. The library draws nothing; `maskClass` only colors the
mask it builds around the area.

The region comes from measuring the view and the area in the same layout (`ElementRef::measure`, both asked before
either is awaited) whenever either is laid out, older answers dropped. The mask is not measured but built: four
views inside the `ScanArea`, absolutely placed, reaching out by the view's longer side and cut by the view's
`overflow_hidden`, so it stays aligned in the same frame as the area, also while rotating; the top and bottom ones
are full width and the side ones as high as the area, so no two overlap and darken twice.

## Consequences

- A view between the container and the area that moves on its own does not trigger a measurement, so the region
  is stale until the next layout of either. NSH's `watch_measure` would fix this once it is public.
- The mask is drawn at the `ScanArea`'s place in the tree: over the views before it, under those after. Its four
  views are mounted from the start, empty without `maskClass`: a mask mounting in the same pass as the area's children
  would land over them, since NSH inserts a branch on top when the branch after it mounts with it.
- With several `ScanArea`s, the last one mounted is the one read; one leaving clears only itself.

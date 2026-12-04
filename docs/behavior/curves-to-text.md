# Curves to Text

Text > Curves to Text (#4712) turns one selected curve that draws a row
of capitals and figures (lettering converted to curves, or traced from
a picture) back into artistic text.

- The curve is drawn as a picture with its capitals 28 pixels tall and
  read the way the trace reads small print (`trace_text::read_curves`,
  see `trace-text.md`): every candidate face draws the row, and the face
  that differs least from it, within the trace's own limits, is kept,
  with the letters it read. The faces are the free fonts that come with
  TraceDraw and the fonts installed.
- The reading runs off the interface thread behind a window titled
  Curves to Text: "Reading the curves as text", the stage (drawing the
  curves as a picture, comparing the letters with N fonts, fitting the
  closest fonts, placing the letters and spaces), a bar with the
  percentage, the time taken, and Cancel (Esc and the close button
  too), which stops the reading and leaves the curve. In the browser it
  runs in the frame and only the message below is shown.
- Spaces: where two letters stand farther apart than the face sets
  them, by over half the face's word space, the text has a space. The
  row's own spacing (letters set wide) is the lower median of the gaps
  (with only two letters at most 0.4 of a word space), so a row set wide
  gets no spaces and words still get theirs (`trace_text::with_spaces`).
- When the face's family is installed, the curve becomes artistic text
  in that family (bold from weight 600), sized so its letters are as
  tall as the curve and moved onto it, keeping the curve's fill, outline
  and transform, in one undo step. A message says "Done", the text and
  the face.
- Otherwise the curve stays and a message says "Not possible" and why:
  nothing or more than one curve selected, a curve of no size, a row
  too long to read at once, fewer than two separate letters, no fonts
  to compare with, no face that draws it, the closest face (named, with
  what it read) too far from the curves, its font not installed (named),
  or the curve changed while it was read. The status line says the same.
- Only capitals and figures are read, as in the trace; lower case does
  not match and the curve stays.

Checks: `curves_to_text::tests`, `trace_text::tests::curves_read_back_as_text`,
`trace_text::tests::words_read_back_with_their_spaces`.

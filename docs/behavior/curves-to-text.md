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
- When the face's family is installed, the curve becomes artistic text
  in that family (bold from weight 600), sized so its letters are as
  tall as the curve and moved onto it, keeping the curve's fill, outline
  and transform, in one undo step. The status line names the text and
  the face.
- When the face is not installed, the curve stays and the status line
  names the font to install. When no face draws the curve, or the
  selection is not one curve, the curve stays and the status line says
  why.
- Only capitals and figures are read, as in the trace; lower case does
  not match and the curve stays.

Checks: `curves_to_text::tests`, `trace_text::tests::curves_read_back_as_text`.

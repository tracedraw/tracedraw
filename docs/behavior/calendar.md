# Calendar

Object > Insert > Calendar opens a dialog that builds a calendar from
tables (#4662):

- Year (this year at first) and Months: the whole year or one month.
- Months across: how many months stand side by side for a whole year (3 at
  first, so 4 rows).
- Week starts on: Monday or Sunday.
- Language of the month and day names: the program's own language at
  first, or any of the languages the program is translated into.
- Day cell (8 mm, square), text size (9 pt) and font (Arial).
- Sunday colour (red), and "Saturdays in the same colour".
- Lines round the days: cell borders on or off.

Each month is one table: the month name merged across the top row (with
the year when a single month is made), the day names, then one row per
week. A whole year gets the year as a title above the months. OK puts
the calendar in the middle of the page as one group named "Calendar",
selected, in one undo step; ungroup it to edit a month as an ordinary
table. The dialog keeps its settings for the next calendar
(`ui::calendar::tests`). F1 opens the Tables help page.

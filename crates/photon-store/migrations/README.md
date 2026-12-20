Migrations are immutable once released: sqlx stores a checksum of each applied
file and refuses to open a database whose migration changed (even a comment).
Add a new numbered file instead of editing an existing one.

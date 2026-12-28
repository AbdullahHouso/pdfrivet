## PDFRivet – English (source language)
## Every other language falls back to these strings.

# The name stays "PDFRivet" (Latin letters) in every language.
app-name = PDFRivet
app-tagline = A free, fast PDF reader and editor

## Toolbar

open-file = Open PDF…
open = Open
toggle-sidebar = Show or hide the sidebar
previous-page = Previous page
next-page = Next page
page-number = Page number
# Shown after the page number box, e.g. "of 12"
of-total = of { $total }
zoom = Zoom
zoom-in = Zoom in
zoom-out = Zoom out
# $percent is a whole number, e.g. 125
zoom-level = { $percent }%
fit-width = Fit width
fit-page = Fit page
rotate-view = Rotate view
actual-size = Actual size
mouse-mode = Mouse mode
tool-select = Select (V)
tool-hand = Hand: drag to move (H)
page-display = Page display
single-page = Single page
two-pages = Two pages
continuous-scrolling = Continuous scrolling
side-by-side = Side by side
side-by-side-hint = Show two open files side by side
show-side-by-side = Show side by side
close-side-by-side = Close side by side
sync-scrolling = Sync scrolling
pages-rtl = Pages right to left
pages-rtl-hint = Two-page spreads start on the right, like Arabic books. PDFRivet sets this from the document's language.
print = Print…
# Shown while pages are rendered for printing, e.g. "Preparing 3 of 15 pages for printing…"
print-title = Print
print-pages = Pages to print
print-current-page = Current page ({ $page })
print-all-pages = All pages ({ $count })
print-custom-pages = Pages:
print-range-example = e.g. 1-5, 8, 11-13
print-range-invalid = Use page numbers from 1 to { $count }, like 1-5, 8.
printer = Printer
printers-loading = Looking for printers…
printers-none = No printers found. You can still use the system dialog.
printer-default = default
printer-properties = Printer properties…
copies = Copies
collate = Collate
grayscale = Grayscale
print-subset = Subset
subset-all = All pages in range
subset-odd = Odd pages only
subset-even = Even pages only
print-reverse = Reverse order
page-sizing = Page sizing
sizing-fit = Fit
sizing-shrink = Shrink oversized
sizing-actual = Actual size
sizing-custom = Custom scale
paper = Paper
paper-size = Paper size
orientation = Orientation
orientation-auto = Automatic
orientation-portrait = Portrait
orientation-landscape = Landscape
two-sided = Two-sided
duplex-off = Off
duplex-long = Flip on long edge
duplex-short = Flip on short edge
print-preview = Preview
# e.g. "Page 3 of 12" in the print preview
print-preview-position = { $index } / { $total }
print-scale = Scale { $percent }%
print-sheets = { $count ->
    [one] 1 sheet of paper
   *[other] { $count } sheets of paper
}
print-system-dialog = Use the system print dialog…
print-button = Print
printing-sending = Sending to the printer…
preparing-print = Preparing { $done } of { $total } pages for printing…
menu = Menu
theme = Theme
theme-system = System
theme-light = Light
theme-dark = Dark
theme-black = Black
page-tone = Page color
page-tone-original = Original
page-tone-warm = Warm
page-tone-green = Green
page-tone-dimmed = Dimmed
page-tone-dark = Dark
language = Language
open-documents-in = Open documents in
documents-tabs = Tabs
documents-windows = Separate windows
taskbar-tabs = Show each tab in the taskbar
about = About PDFRivet
settings-menu = Settings…
settings = Settings
settings-general = General
settings-appearance = Appearance
settings-reading = Reading
updates = Updates
check-now = Check now
page-tone-hint = Laid over the pages while you read; your files aren't changed. Each document remembers the colour you last used for it.
animations = Enable animations
reading-defaults-hint = How documents open the first time. After that, each file reopens the way you left it: page, zoom, page display and scrolling.

## Saving

save = Save
save-as = Save as…
dont-save = Don't save
unsaved-changes = Unsaved changes
unsaved-title = Save your changes?
unsaved-message = “{ $name }” has changes that aren't saved yet.
unsaved-message-many = { $count ->
    [one] One document has changes that aren't saved yet.
   *[other] { $count } documents have changes that aren't saved yet.
}

## Forms

form-field = Form field

## Tabs

open-documents = Open documents
new-tab = New tab
close-tab = Close { $name }

## Sidebar

thumbnails = Pages
thumbnail-size = Thumbnail size
thumbnails-smaller = Smaller thumbnails
thumbnails-bigger = Bigger thumbnails
resize-sidebar = Resize the sidebar
bookmarks-tab = Bookmarks
bookmarks = Bookmarks
bookmarks-empty = No bookmarks yet. Press Ctrl+B to bookmark the page you're on.
bookmarks-protected = Bookmarks can't be changed in password-protected PDFs yet.
bookmark-add = Add bookmark
bookmark-add-inside = Add bookmark inside
bookmark-rename = Rename
bookmark-delete = Delete bookmark
page-n = Page { $page }
go-to-page-n = Go to page { $page }

## Start screen

drop-hint = …or drop PDF files anywhere in this window.
drop-to-open = Drop to open
recent-files = Recent files
file-menu = File
open-recent = Open recent
no-recent-files = No recent files
clear-recent = Clear recent files
folders = Folders
start-view = What to show
folder-add = Add folder…
folders-empty = Add the folders you keep PDFs in, and find them here with their subfolders every time you open PDFRivet.
folders-search = Find a file or folder
folders-none-found = Nothing found
folders-more-found = Only the first { $count } are shown. Type more to narrow it down.
folder-refresh = Refresh
folder-remove = Remove from this list
folder-rename = Rename
folder-move = Move to folder…
folder-missing = Not available
folder-scanning = Looking…
folder-no-pdfs = No PDF files here
folder-truncated = This folder has too many PDFs to list them all. Add its subfolders one by one instead.
folder-renamed = Renamed to “{ $name }”
folder-moved = Moved “{ $name }” to “{ $folder }”
error-file-exists = There’s already a file with this name there. Nothing was changed.
error-file-in-use = This file is open. Close it first, then try again.
error-invalid-file-name = A file can’t have this name. Leave out / \ : * ? " < > |
error-move-failed = The file couldn’t be moved or renamed. Check that you can change files in that folder.
close-document = Close
file-not-found-title = File not found
file-not-found-message = “{ $name }” may have been moved, renamed or deleted.
remove-from-recent-short = Remove from recent files
file-missing = File not found
remove-from-recent = Remove { $name } from recent files
pdf-files = PDF documents

## Password dialog

password-title = Password required
password-prompt = “{ $name }” is protected. Enter its password to open it.
password = Password
cancel = Cancel

## Document properties

document-properties = Document properties…
document-properties-title = Document properties
props-description = Description
props-protected-note = This document is password-protected, so its description can't be changed yet.
props-title = Title
props-author = Author
props-subject = Subject
props-keywords = Keywords
props-creator = Created with
props-producer = PDF producer
props-created = Created
props-modified = Modified
props-file = File
props-file-name = File name
props-location = Location
open-file-short = Open
show-in-folder = Show in folder
props-file-size = File size
props-pages = Pages
props-page-size = Page size
props-unit = Unit
props-pdf-version = PDF version
props-advanced = Advanced
props-tagged = Tagged PDF
props-protected = Password-protected
props-allowed = What this document allows
perm-print = Printing
perm-copy = Copying text and images
perm-modify = Editing pages
perm-fill-forms = Filling in forms
perm-annotate = Comments and annotations
yes = Yes
no = No
ok = OK

## About

version = Version { $version }
about-license = Free and open source under the Mozilla Public License 2.0.
website = Website
close = Close

## Text
copy-text = Copy
select-all = Select all

## Search
search-placeholder = Find in document
search-tab = Search
search-searching = Searching…
search-no-results = No results
search-count = { $current } of { $total }
search-results = { $total ->
    [one] 1 result
   *[other] { $total } results
}
search-page = Page { $page }
search-match-case = Match case
search-whole-word = Whole words only
search-previous = Previous result
search-next = Next result
search-show-all = All results
search-selection = Search for selected text
search-pane-empty = Search the document’s text. Arabic is found with or without diacritics, and digits in any script.

author-name = Your name
author-name-hint = Shown as the author of your comments and drawings. Leave empty to use your computer’s user name.
## Annotations
annotate = Annotate
annotate-tools = Annotation tools
annotate-close = Close annotation tools
annot-select = Select and move annotations
annot-hint = Pick a tool. Highlight, underline, strikeout and redact work on text you select, or on an area you drag over (for scans and pictures).
annot-area = Select an area
annot-area-hint = Drag over what you want to select. Shift+click adds or removes one.
annot-selected = { $count ->
    [one] 1 selected
   *[other] { $count } selected
}
annot-highlight = Highlight
annot-underline = Underline
annot-strikeout = Strikeout
annot-pen = Pen
annot-rectangle = Rectangle
annot-ellipse = Ellipse
annot-line = Line
annot-arrow = Arrow
annot-note = Sticky note
annot-text = Text box (T)
text-placeholder = Type here
text-edit = Edit text
text-font = Font
text-font-search = Find a font
text-font-none = No font matches.
text-fonts-bundled = PDFRivet fonts
text-fonts-arabic = With Arabic letters
text-fonts-other = Other fonts
text-size = Font size
text-bold = Bold
text-align = Text across the box
text-align-auto = Start side (follows the text direction)
text-align-left = Left
text-align-center = Centre
text-align-right = Right
text-valign = Text down the box
text-valign-top = Top
text-valign-middle = Middle
text-valign-bottom = Bottom
text-dir = Text direction
text-dir-auto = Direction from the text
text-dir-rtl = Right to left
text-dir-ltr = Left to right
comment-kind-text = Text boxes
annot-eraser = Eraser (drawings and shapes)
annot-style = Style
annot-custom-color = Other colour…
annot-width = Width
annot-opacity = Opacity
annot-fill = Fill
annot-comment = Comment
annot-comment-placeholder = Write a comment…
annot-delete = Delete
signature = Signature
signature-new = New signature…
signature-new-title = New signature
signature-choose-button = Choose a picture…
signature-draw = Draw
signature-image = From a picture
signature-draw-here = Sign here
signature-ink = Ink colour
signature-ink-black = Black
signature-ink-blue = Blue
signature-ink-red = Red
signature-clear = Clear
signature-choose-picture = A photo or scan of your signature on white paper.
signature-picture-error = That picture couldn’t be opened. Try a PNG or JPEG file.
signature-picture-empty = Nothing left: move the slider to the right.
signature-background = Remove background
signature-background-hint = Move the slider until the paper is gone and the signature is complete.
signature-keep = Save this signature for next time
signature-use = Use signature
signature-delete = Delete this signature
# Editing the text already on a page (the Edit text tool).
annot-edit = Edit text
edit-hint = Click a line to change its text. Enter saves it, Esc cancels.
edit-hint-paragraph = Click a paragraph to change its text. Enter saves it, Shift+Enter starts a new line, Esc cancels.
edit-hint-some = Some text on this page can’t be edited.
edit-hint-scan = This page is a scanned picture, so it has no text to edit.
edit-hint-unreadable = The text on this page can’t be edited: the file doesn’t say which letters it has.
edit-hint-none = There is no text to edit on this page.
edit-by = What a click edits
edit-by-paragraph = Paragraph
edit-by-paragraph-hint = Edit whole paragraphs: words move from line to line as you change them
edit-by-line = Line
edit-by-line-hint = Edit one line at a time: the other lines stay as they are
edit-line = Edit: { $text }
edit-font-missing = This text is in { $font }, which isn’t installed on your computer. { $other } will be used instead, and may look slightly different.
edit-font-unknown = The font of this text isn’t installed on your computer. { $other } will be used instead, and may look slightly different.
edit-font-forbidden = This text is in { $font }, and its maker doesn’t allow putting it in files. { $other } will be used instead, and may look slightly different.
edit-continue = Continue
edit-other-font = Choose another font
edit-font-used = Font of the new words:
edit-too-long = The line is now longer than its place.
edit-still-too-long = The line is still longer than its place, even smaller.
edit-too-long-paragraph = The text now runs into what’s below it, or past its edge.
edit-still-too-long-paragraph = The text still doesn’t fit its place, even smaller.
edit-shrink = Make it smaller
edit-keep-size = Keep its size
edit-signed-title = This document is signed
edit-signed = Changing its text makes the digital signature invalid. To keep the signed file, save under another name.
edit-signed-go = Edit anyway
# Redaction.
annot-redact = Redact
redact-hint = Select text, or drag over an area. Marked areas are removed for good when you save.
redact-apply = { $count ->
    [one] Apply 1 redaction
   *[other] Apply { $count } redactions
}
redact-unmark = Remove this mark
redact-confirm-title = Apply redactions?
redact-confirm = { $count ->
    [one] The marked area will be blacked out and what’s under it removed from the file for good. This can’t be undone.
   *[other] The { $count } marked areas will be blacked out and what’s under them removed from the file for good. This can’t be undone.
}
redact-confirm-apply = Redact and save
redact-confirm-apply-now = Redact
undo = Undo
redo = Redo

## Errors (keys match rivet-core ErrorCode)

error-library-not-found = The PDF engine (PDFium) could not be loaded. Please reinstall PDFRivet.
error-file-not-found = The file could not be found.
error-password-required = This PDF is protected with a password.
error-wrong-password = Wrong password. Please try again.
error-invalid-pdf = This file is damaged or is not a PDF.
error-page-out-of-range = That page does not exist.
error-document-not-open = The document is no longer open.
error-engine-stopped = The PDF engine stopped unexpectedly. Please restart PDFRivet.
error-cancelled = The request was cancelled.
error-read-only-field = This field can't be changed.
error-save-failed = The file could not be saved. Check that you can write to that folder, or use “Save as…”.
error-copy-not-allowed = The author of this PDF doesn’t allow copying its text.
error-annotate-not-allowed = The author of this PDF doesn’t allow adding comments or drawings.
error-annotation-not-found = That annotation no longer exists.
error-read-only-annotation = This annotation can’t be changed, only deleted.
error-redact-protected = Redaction isn’t possible in password-protected PDFs yet.
error-edit-protected = Text can’t be changed in password-protected PDFs yet.
error-unreadable-letter = This word has a letter the file doesn’t identify (shown as �). Type the whole word again.
error-no-font-for-letter = None of the available fonts has one of these letters. Try another font.
error-font-not-embeddable = The maker of this font doesn’t allow putting it in files. Choose another font.
error-io = The file could not be read.
error-internal = Something went wrong.
dismiss = Dismiss
error-assemble-not-allowed = The document's author doesn't allow changing its pages.
error-undo-unavailable = This change can no longer be undone.

## Updates
check-updates = Check for updates…
auto-update = Check for updates automatically
update-checking = Checking for updates…
update-up-to-date-title = PDFRivet is up to date
update-up-to-date = You have the latest version ({ $version }).
update-available-title = Update available
update-available = PDFRivet { $version } is available. You have { $current }.
update-notes = What's new
update-now = Update now
update-later = Later
update-skip = Skip this version
update-downloading = Downloading the update… { NUMBER($progress, style: "percent") }
update-downloading-unknown = Downloading the update…
update-installing = Installing… PDFRivet will restart in a moment.
update-check-failed = Couldn't check for updates
update-install-failed = Couldn't install the update
update-error-offline = Check your internet connection and try again.
update-error-unavailable = Update information isn't available right now. Please try again later.
update-error-other = Something went wrong. Please try again later.
try-again = Try again

## Comments panel
toggle-comments = Show or hide comments
resize-comments = Resize the comments panel
comments = Comments
comments-search = Search comments
comments-kinds = Show only
comments-author = Author
comments-all-authors = All authors
comments-loading = Reading annotations…
comments-empty = No annotations yet. Highlights, drawings, shapes and notes you add show here, with their comments.
comments-none-match = Nothing matches.
comments-clear-filter = Show all
comment-kind-highlight = Highlights
comment-kind-underline = Underlines
comment-kind-strikeout = Strikeouts
comment-kind-ink = Drawings
comment-kind-shape = Shapes
comment-kind-note = Notes
comment-kind-stamp = Signatures and stamps
comment-kind-other = Other annotations
comment-no-author = Unknown author
comment-edit = Edit comment
reply = Reply
reply-placeholder = Write a reply…
reply-edit = Edit reply
reply-delete = Delete reply
more-actions = More actions
just-now = just now

## Default PDF app
default-app = Default PDF app
default-app-title = Open PDFs with PDFRivet?
default-app-text = Your PDF files open in another app. Make PDFRivet the default to open them here.
default-app-make = Make default
default-app-not-now = Not now
default-app-never = Don’t ask again
default-app-windows-steps = In the Windows settings that opened, click .pdf and choose PDFRivet.
default-app-open-settings = Open settings again
default-app-is-default = PDFRivet opens your PDF files.
default-app-not-default = Your PDF files open in another app.
default-app-ask = Offer to make PDFRivet the default

## Page tools
tools = Tools
tools-this-document = This document
tools-create = Create
organize-pages = Organize pages
organize-done = Done
organize-hint = Drag pages to put them in order. Ctrl+click or Shift+click selects several.
organize-selected = { $count ->
    [one] 1 page selected
   *[other] { $count } pages selected
}
organize-size = Thumbnail size
organize-discard-title = Discard the changes to the pages?
organize-discard-text = The pages stay as they were.
organize-discard = Discard
organize-keep = Keep organizing
organize-last-page = A document needs at least one page.
organize-redactions-first = Apply or remove the marked redactions first.
organize-inserted-from = From { $file }
organize-blank-page = Blank page
rotate-clockwise = Rotate clockwise
rotate-counterclockwise = Rotate counter-clockwise
delete-pages = Delete
delete-page = Delete page
duplicate-pages = Duplicate
insert-blank-page = Insert blank page
insert-from-file = Insert pages from a file…
extract-pages = Extract pages…
extract-page = Extract page…
extract-title = Extract pages
extract-pages-label = Pages
extract-pages-hint = For example 1-3, 7
extract-delete-after = Delete them from this document
extract-run = Extract…
extract-name = { $name } (pages { $pages })
extract-done = Pages saved to { $file }.
extract-apply-first = Click Done first: pages are extracted as they are in the document.
merge-tool = Merge PDFs…
merge-title = Merge PDFs
merge-empty = Add the PDFs to merge, in the order you want them.
merge-add = Add files…
merge-range-hint = Leave the pages empty for all of them, or type some, like 1-3, 7.
merge-all-pages = All { $count } pages
merge-pages-of = Pages of { $name }
merge-unlock = Unlock
merge-move-up = Move up
merge-move-down = Move down
merge-remove = Remove
merge-bookmark-files = Add a bookmark for each file
merge-open-after = Open the merged file
merge-run = Merge…
merge-name = Merged
merge-done = Merged into { $file }.
split-tool = Split…
split-title = Split into several files
split-mode-every = Every few pages
split-pages-per-file = Pages in each file
split-mode-ranges = By page ranges
split-ranges-hint = One file for each range, for example 1-3, 4-10, 11
split-mode-bookmarks = At each bookmark
split-no-bookmarks = This document has no bookmarks to split at.
split-folder = Folder
split-choose-folder = Choose…
split-count = { $count ->
    [one] Makes 1 file
   *[other] Makes { $count } files
}
split-run = Split
split-done = { $count ->
    [one] Saved 1 file.
   *[other] Saved { $count } files.
}
print-not-allowed = The document's author doesn't allow printing it.
protect-tool = Password protection…
protect-title = Password protection
protect-need-open = Require a password to open the file
protect-repeat = Type it again
protect-weak = Short passwords are easy to guess; 8 characters or more is better.
protect-restrict = Restrict printing, copying and changes
protect-owner-password = Permissions password
protect-owner-hint = Needed to change these restrictions or the protection later. It must differ from the password to open.
protect-allow-print = Allow printing
protect-allow-copy = Allow copying text and images
protect-allow-edit = Allow changing pages and content
protect-allow-forms = Allow filling in forms
protect-allow-comments = Allow comments and annotations
protect-choose-one = Choose a password to open, restrictions, or both.
protect-mismatch = The passwords don't match.
protect-same = The permissions password must differ from the password to open.
protect-keep-safe = Keep your passwords somewhere safe: a forgotten password can't be recovered.
protect-run = Protect and save
protect-remove = Remove protection
protect-now-password = This file needs a password to open. Setting new protection replaces it.
protect-now-restricted = This file has restrictions. Setting new protection replaces them.
protect-locked = Someone restricted what can be done with this file. Type its permissions password to change or remove the protection.
protect-done = Saved with the new protection.
error-owner-password-required = Changing this file's protection needs its permissions password.
repair-tool = Repair a PDF…
repair-name = { $name } (repaired)
repair-done = { $pages ->
    [one] Repaired: 1 page saved to { $file }.
   *[other] Repaired: { $pages } pages saved to { $file }.
}
repair-try = Try to repair
error-not-repairable = The file is too damaged: no pages could be recovered.
export-tool = Export as images…
export-title = Export pages as images
export-format = Format
export-resolution = Resolution
export-dpi = { $dpi } dpi
export-quality = Quality: { $quality }%
export-png-hint = PNG keeps every detail; best for text and drawings.
export-jpeg-hint = JPEG makes smaller files; best for photos and scans.
export-run = Export
export-stop = Stop
images-tool = Images to PDF…
images-title = Images to PDF
images-empty = Add pictures (JPEG, PNG, WebP, BMP, GIF or TIFF); each becomes a page, in this order. You can also drop pictures on the window.
images-add = Add pictures…
images-files = Pictures
images-page-size = Page size
images-letter = US Letter
images-same-size = Same as the picture
images-margin = Margin
images-margin-none = None
images-margin-small = Small
images-margin-large = Large
images-open-after = Open the new PDF
images-run = Make PDF…
images-done = PDF saved as { $file }.
error-unsupported-image = One of the pictures can't be read: it may be damaged, too big, or a kind PDFRivet doesn't read.
compress-tool = Compress…
compress-title = Compress
compress-lossless = Lossless
compress-lossless-hint = A more compact file; nothing changes in how it looks.
compress-balanced = Recommended
compress-balanced-hint = Pictures at 150 dpi: much smaller, fine on screen and on paper.
compress-strong = Strongest
compress-strong-hint = Pictures at 100 dpi: smallest, for sending by email; still readable.
compress-run = Compress…
compress-name = { $name } (compressed)
compress-working = Compressing… big files with many pictures take a little while.
compress-done = { $before } → { $after } ({ $percent }% smaller).
compress-no-gain = This file can't be made smaller; no copy was made.
error-compress-protected = Password-protected files can't be compressed. Remove the protection, compress, then protect the new file.
flatten-tool = Flatten…
flatten-title = Flatten annotations and form fields?
flatten-text = Comments, drawings, signatures and form fields become part of the pages: they look the same everywhere, but can no longer be changed or filled in. Ctrl+Z undoes it until you close the document.
flatten-run = Flatten
flatten-done = Flattened. Save to keep it this way.
html-tool = Web page or HTML to PDF…
html-title = Web page or HTML to PDF
html-from-url = Web address
html-from-file = HTML file
html-address = Address
html-privacy = PDFRivet downloads this page from the internet, the same way a browser visit does. It opens without your browser's logins.
html-no-file = No file chosen
html-file-hint = Pictures and styles next to the file are included; ones from the internet are downloaded.
html-orientation = Orientation
html-portrait = Portrait
html-landscape = Landscape
html-backgrounds = Include background colours and pictures
html-run = Make PDF…
html-working = Loading and printing the page…
error-invalid-url = That isn't a web address PDFRivet can open (it starts with http:// or https://).
error-html-timeout = The page didn't finish loading. Check the address and your connection, then try again.
error-html-failed = The page couldn't be turned into a PDF.

# Changelog

What changed in each version of PDFRivet. The section for a version is also shown on its
GitHub release and in the app's update dialog, so write it for users, not developers.
The format follows [Keep a Changelog](https://keepachangelog.com), and versions follow
[Semantic Versioning](https://semver.org).

## [Unreleased]

## [0.4.0] – 2026-12-28

PDFRivet now edits the text already in a PDF, keeps your PDF folders on the start page, and
lets you select several annotations at once.

### Edit text
- Edit text already in a PDF (pencil → Edit text, or E): click a paragraph, type, and press Enter. Words move between its lines as the text gets longer or shorter, and Shift+Enter starts a new line. Choose Line in the bar to change a single line and leave the others alone. Only the words you change are touched; the rest of the page stays exactly as it was. Works for Arabic and other right-to-left text, with undo.
- New words use the document's own font when it has the letters, or the same font from your computer. If neither is there, PDFRivet names the missing font and the one it will use instead, and lets you pick another.
- If the longer text doesn't fit above what's below it, you can shrink it or keep its size. Digitally signed documents get a warning first, as any change breaks the signature.

### Folders
- The start page has your folders: add the ones you keep PDFs in (Add folder…, or drop them on the window) and they're there every time you open PDFRivet, with their subfolders and how many PDFs each has. Folders without any PDF are left out, and a search box finds files by name in all of them, whatever the Arabic diacritics or letter variants (أ, ا).
- Move a PDF to another folder by dragging it there, or right-click → Move to folder…; F2 renames it. Undo takes it back, no file is ever replaced, and files that are open are left alone. Removing a folder from the list changes nothing on your disk.
- The list shows at once and is brought up to date in the background. Files are listed without being opened, so those kept online (OneDrive) aren't downloaded.

### Annotate
- Select several drawings, notes, text boxes, shapes and signatures at once, then move, recolour or delete them together; one Ctrl+Z undoes it. Drag over them with the new Select an area tool (next to the arrow; Ctrl+A there selects everything on the page), or Shift+click or Ctrl+click them one by one. Highlights can be added with a click, and stay on their text when the others move.

### Fixed
- After applying redactions, selecting text on the page no longer uses the old text.
- In Arabic, the side panel's scrollbar no longer sits right next to the page's: both are on the right.

### Good to know
- Editing text doesn't move what's below a paragraph out of its way yet, and doesn't work on scanned pages or password-protected files.
- Moving and renaming on the start page is for PDF files, not whole folders. The search there looks at file names, not inside the files.

## [0.3.0] – 2026-10-19

PDFRivet now works on whole files: organize, merge, split and extract pages, compress,
protect with a password, repair, flatten, and convert to and from images and web pages.
Two open files can also be shown side by side.

### Pages
- Organize pages (Tools menu, or right-click a thumbnail): every page as a big thumbnail. Drag pages into a new order, turn them, delete or duplicate them, add blank pages or pages from another PDF, with undo while you work. Done applies everything at once, and Ctrl+Z undoes it all in one step. Works the same in right-to-left layouts.
- Right-click a thumbnail to turn that page, delete it, or extract it into a new file. Turning pages here changes the file; the toolbar's rotate button still only turns your view.
- Extract pages (Tools menu): save some pages as a new PDF, and optionally delete them from this one.
- Merge PDFs (Tools menu or the start page): put files in order, take all or some pages of each, unlock password-protected ones, and get one PDF with a bookmark per file (each file's own bookmarks under it). Form fields keep working; fields with the same name in different files are renamed so they don't share a value.
- Split (Tools menu): into a file every few pages, one per page range ("1-3, 4-10"), or one per bookmark (named after it). Files go next to the document or into a folder you choose, and never overwrite existing ones.
- Extracted and split files keep the document's title and author, and the bookmarks and form fields of their pages.
- Deleted pages really leave the saved file, as with redaction. Bookmarks follow their pages; bookmarks of deleted pages go.
- Flatten (Tools menu): comments, drawings, signatures and form fields become part of the pages, so they look the same everywhere and can't be changed. One Ctrl+Z undoes it.

### Convert
- Export as images (Tools menu): save all or some pages as PNG or JPEG at 72–600 dpi, into a folder, with progress (Stop anytime).
- Images to PDF (Tools menu, the start page, or drop pictures on the window): JPEG, PNG, WebP, BMP, GIF and TIFF pictures become pages, in the order you choose, on A4, US Letter or pages the size of each picture, with or without a margin. JPEG photos go in unchanged (no quality lost); phone photos taken sideways are turned upright.
- Web page or HTML to PDF (Tools menu): type a web address or pick an HTML file; it's printed to PDF by your system's own web engine (A4 or US Letter, portrait or landscape, margins, backgrounds). Web pages load the way a browser visit does, in a separate window without your browser's logins that can't reach anything in PDFRivet.

### Compress, protect, repair
- Compress (Tools menu): a smaller copy of the document. Lossless packs the file tighter and stores repeated fonts and drawings once (often a fifth smaller, nothing changes); Recommended and Strongest also scale pictures down to 150 or 100 dpi and store photos as JPEG. Drawings and screenshots stay sharp; pictures it can't redo faithfully are left as they are.
- Password protection (Tools menu): require a password to open the file, restrict printing, copying, changes, forms and comments (with a separate permissions password), or remove the protection. Files are protected with AES-256. Changing a restricted file's protection asks for its permissions password, as in Acrobat.
- Repair a PDF (Tools menu, or "Try to repair" when a file won't open): saves a mended copy of a damaged file, with the pages that could be recovered.

### Reading
- Side by side: show two open files next to each other (the toolbar's Side by side button, or right-click a tab), for reading a book beside its answers or comparing two versions. Drag the divider to share the width; click a file to work on it. Sync scrolling (off at first) moves both together, keeping the pages as far apart as they were.
- The start page has the tools too, beside your recent files (stacked in a narrow window).
- Pinch to zoom on a touchpad zooms the pages.
- PDFRivet offers to become your default PDF app when another app opens PDF files (once, after you open a file; "Not now" waits a week). Settings → General shows which app opens your PDFs. On Windows this opens PDFRivet's page in the Windows settings, and the installer's last page has a link to it.

### Changed
- Saved files name PDFRivet as their producer and get an updated modification date. The program the document was made in (Creator) is kept.
- The interface's labels and buttons can no longer be selected like text.

### Fixed
- Restrictions set by a document's author (no copying, no comments, no printing) were ignored in files protected with AES-256, the most common kind today. They are now respected, and Print is disabled when printing isn't allowed.
- Titles, authors, bookmarks, comments and form fields that another app saved in the wrong text encoding (UTF-8 without a marker) no longer show as garbled letters like "Ø¬Ù‘Ù–Ù—": they show in their own language, Arabic or any other, in password-protected files too. Changing the document's description no longer saves such a garbled title back into the file.
- Opening PDFRivet (or a PDF with it) no longer flashes a white window, then the start page, before the document; with two screens, the window no longer appears on one screen and jumps to the other. It now appears once, where you left it, with the document in it.
- After jumping to a page with small pages in view, the page you jumped to is the one highlighted in the thumbnails.
- Shortcuts no longer act on the document behind an open dialog (Ctrl+A in Settings selected the page's text; Ctrl+O opened a file).
- Zooming with Ctrl+wheel or a touchpad pinch now zooms where the pointer is, across as well as up and down.
- Fit page no longer shows scrollbars for a page that fits (with display scaling such as 125 % on Windows).
- Arabic typed into a form field now keeps its letters joined at any zoom, in PDFRivet and in other readers. Before, words fell apart into separate letters. It works in every kind of form, including ones that ask readers to draw their fields and fields shown on several pages, in the form's own font when that font has the letters. The field keeps its background and border (dashed ones too), centred fields stay centred, turned fields stay turned, and text too long for an auto-sized field gets smaller. After Flatten, that Arabic can still be searched and copied. Password fields and fields with a box per letter keep their usual look.
- Reading a page at a time, turning to the next page no longer sometimes takes seconds in big, image-heavy files: the page you turn to is drawn before anything else (thumbnails, pages prepared ahead), and the next page is prepared ahead at high zoom on high-DPI screens too.

### Good to know
- Password-protected files can't be compressed yet: remove the protection, compress, then protect the new file.

## [0.2.0] – 2026-10-10

PDFRivet now edits: select and search text, annotate, sign, write on pages, redact,
bookmark and comment, with Arabic and other right-to-left languages handled properly
everywhere.

### Text and search
- Select text with the mouse: drag, double-click a word, triple-click a line, Shift+click to extend, Ctrl+A for everything. Works the same in Arabic and other right-to-left text.
- Copy with Ctrl+C or the right-click menu (PDFs whose author doesn't allow copying say so). Arabic words with the lam-alef ligature (لا) are copied correctly.
- Find in document with Ctrl+F: results are highlighted as you type; Enter / Shift+Enter or F3 / Shift+F3 step through them. Match case and whole-word options.
- Arabic is found with or without diacritics, with any form of alef (أ إ آ ا), with ى or ي, and in old PDFs that store letters in their joined forms. Digits match in any script (١٢٣ finds 123).
- Every result with the text around it in the sidebar's Search tab.

### Annotations
- A new Annotate toolbar (A): highlight, underline and strike out text, draw with a pen, add rectangles, ellipses, lines, arrows and sticky notes, and erase drawings.
- Highlight, underline or strike out selected text from the right-click menu too; on scanned pages and pictures, drag over the area instead.
- Pick each tool's colour, line width and opacity; rectangles and ellipses can be filled. Your choices are remembered.
- Click an annotation to move it, resize it, change its colour, add a comment or delete it. Moving keeps its look (an iPad highlighter stroke stays rounded and see-through), and nothing blinks while you work.
- Undo and redo with Ctrl+Z and Ctrl+Y, even for deletions and even after saving.
- Annotations are saved the standard way, so other PDF readers show them too. Settings → General has the name shown as their author.

### Text boxes
- Write on any page with the Text tool (T): click and type. The box grows with your text; drag its side to set a width so lines wrap, or its bottom to make room and place the text at the top, middle or bottom. Double-click a box (or select it and press Enter) to edit it.
- Arabic is written properly: joined letters, ligatures, right-to-left lines, and Arabic and English mixed on one line in the right order.
- Choose the font (PDFRivet's own Rubik and Amiri, or any font on your computer), size (Ctrl+[ and Ctrl+] while typing), bold, colour, where the text sits in the box, and its direction (from the text, right to left, or left to right).
- Other readers show text boxes exactly as PDFRivet does, and Acrobat can edit them. Text boxes from other apps whose Arabic came out broken look right once edited in PDFRivet.

### Signatures
- Draw your signature with a mouse, pen or finger, or take it from a photo or scan of your signature on paper (the paper is removed automatically, with a slider to fine-tune it).
- Save signatures for next time (only on your computer), place them with a click, then move and resize them.

### Comments
- A comments panel (toolbar button or Ctrl+Shift+C) lists every annotation, page by page: highlights with the text they mark, drawings and shapes with a small picture, notes, text boxes and signatures. Click one to go to it.
- Write or change comments there and reply to them. Replies are saved the standard way, so Acrobat shows them under the comment.
- Search the comments, or show only some kinds of annotations or one author's.

### Bookmarks
- Bookmark the page you're on with Ctrl+B, the right-click menu or the sidebar's Bookmarks tab; selected text becomes its title.
- Rename (double-click or F2), delete, drag to reorder or nest, or move with Alt+arrow keys. Undo works here too.
- Bookmarks are saved in the PDF itself, so other readers show them. A document's existing bookmarks can be edited the same way.

### Redaction
- Annotate → Redact: select text or drag over an area. When you save (or choose Apply, after a confirmation), the areas are blacked out and what was under them is removed from the file for good.
- A redacted page keeps its exact look, and its other text can still be selected and searched.

### Look and feel
- Drag the sidebar's edge to make it wider (up to a quarter of the window); thumbnails grow with it, and the size slider fits 2, 3 or more per row.
- The + button (or Ctrl+T) opens a new tab with the start page.
- Pages you just saw, and the next page when reading a page at a time, appear instantly. In page-at-a-time mode the mouse wheel turns one page per notch.
- Smooth, quick animations for menus, dialogs, tooltips and panels; Settings → Appearance turns them off.
- Search boxes and other text fields show Arabic in PDFRivet's fonts.
- PDF files get their own icon in Explorer once PDFRivet is your default PDF app (Windows).

### Good to know
- Signatures are signatures you can see, not digital (certificate) signatures. Saving rewrites the file, so a document that already has a digital signature will no longer show it as valid.
- Redaction, editing bookmarks and replying to comments aren't available yet in password-protected PDFs.
- Redaction turns a page's images and drawings into one picture of the page; text on a line that touches a redacted area may no longer be selectable.
- A text box has one style for all its text. On pages rotated in the file, text boxes are written in the page's own orientation.

## [0.1.0] – 2026-10-08

The first version: a fast, everyday PDF reader.

### Reading
- Open several PDFs in tabs: from the app, by drag and drop, or with "Open with" in your file manager.
- Continuous scrolling that stays fast on documents with thousands of pages.
- Single page or two pages side by side, with or without continuous scrolling. Two-page spreads follow the document's reading direction (right to left for Arabic, Persian, Hebrew…).
- Zoom to fit the page or the width, actual size, Ctrl + mouse wheel or pinch; rotate the view.
- Drag the page with the hand tool or the middle mouse button.
- Page thumbnails and the document's outline (table of contents).
- Clickable links, inside the document and to websites.
- Password-protected PDFs.
- Recent files reopen the way you left them: page, zoom, page display, scrolling and page colour; open them from the start screen or File → Open recent. Files that were moved or deleted are marked and can be removed from the list.

### Forms and saving
- Fill in forms: text fields, checkboxes, radio buttons and drop-down lists.
- Save, or save as a new file. Saving over the open file is safe: the file is replaced only once the new one is completely written.

### Printing
- PDFRivet's own print dialog with a live preview: choose the printer, copies, pages, scaling, paper size, orientation, two-sided printing and colour.
- Opens your printer's own settings window on Windows.

### Document properties
- See a document's details (pages, page size, PDF version, creator, security) and edit its title, author, subject and keywords.

### Everything else
- Updates install from inside the app (checked once a day; you can turn this off).
- A multilingual interface that fully mirrors for right-to-left languages.
- Light, dark and pure black themes (or follow the system).
- A Settings window (Ctrl+,) for language, themes, page colour, updates, and how documents open: zoom, single or two pages, continuous scrolling, tabs or separate windows.
- Open documents as tabs (default) or each in its own window.
- Windows: every tab gets its own preview in the taskbar.
- Keyboard shortcuts work with any keyboard layout, including Arabic.
- Page colors for comfortable reading: warm paper, green, dimmed, or dark pages with light text. Only the screen changes, never the file.

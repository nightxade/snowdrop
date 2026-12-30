"""
Videos a contact sends, in the engine of the desktop app. They run onscreen: WebKit loads no video in an offscreen window.
"""
import base64
from pathlib import Path

from common import open_conversation
from harness import ExpectationFailed, journey, pump

CLIP = base64.b64encode((Path(__file__).parent / 'fixtures' / 'portrait.mp4').read_bytes()).decode()  # 360 x 640, 4 s, no sound
TILE = '[data-open-attachment]'
VIDEO = '[role=dialog] video'
PLAYING = f'(document.querySelector({VIDEO!r})?.currentTime ?? 0) > 0.1'
# What can be seen of the video in the viewer, as "width x height" (null while there is nothing to see).
SEEN = (
    f'(() => {{ const v = document.querySelector({VIDEO!r}); if (!v || getComputedStyle(v).visibility === "hidden") return null;'
    ' return `${v.offsetWidth} x ${v.offsetHeight}`; })()'
)


def receive_video(page, sized=True):
    """A contact sends us the clip; `sized` says whether the message tells its width and height."""
    open_conversation(page, 'dm-priya')
    size = 'width: 360, height: 640,' if sized else ''
    page.eval(
        f'const bytes = Uint8Array.from(atob({CLIP!r}), (c) => c.charCodeAt(0));'
        ' const url = URL.createObjectURL(new Blob([bytes], { type: "video/mp4" }));'
        ' return window.__journey.deliver({ conversation: "dm-priya", text: "a clip", attachments:'
        f' [{{ id: "clip", contentType: "video/mp4", fileName: "clip.mp4", size: bytes.length, {size} url }}] }});'
    )
    page.wait_for(f'(document.querySelector({TILE + " video"!r})?.readyState ?? 0) >= 2')


def watch_it_open(page):
    """Opens the clip and returns every size it was seen at until it plays."""
    page.click(TILE)
    sizes = []
    for _ in range(400):
        size = page.eval(SEEN)
        if size and size not in sizes:
            sizes.append(size)
        if sizes and page.eval(PLAYING):
            return sizes
        pump(10)
    raise ExpectationFailed('the video did not start: ' + str(page.eval('document.querySelector("[role=dialog]")?.textContent')))


def close_viewer(page):
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')


@journey(onscreen=True)
def a_video_plays_each_time_it_is_opened_and_keeps_one_size(page):
    """A contact sends a video: the chat shows a frame of it. We open it, close it and open it again, five times: it plays each time, at one size from the first moment it is seen."""
    receive_video(page)
    for _ in range(5):
        sizes = watch_it_open(page)
        if len(sizes) != 1:
            raise ExpectationFailed(f'the video changed size while it opened: {sizes}')
        close_viewer(page)


@journey(onscreen=True)
def a_video_of_unknown_size_is_shown_once_its_size_is_known(page):
    """A video whose message does not say how big it is: the viewer says it is loading, and the video is seen at its own size only."""
    receive_video(page, sized=False)
    sizes = watch_it_open(page)
    if len(sizes) != 1:
        raise ExpectationFailed(f'the video changed size while it opened: {sizes}')


@journey(onscreen=True)
def a_video_the_engine_fails_on_plays_on_without_a_word(page):
    """The engine now and then calls a good file invalid (it is made to here): the video goes on from where it was, and nothing says it could not be displayed."""
    receive_video(page)
    watch_it_open(page)
    page.wait_for(f'document.querySelector({VIDEO!r}).currentTime > 1')
    page.eval(f'(() => {{ const v = document.querySelector({VIDEO!r}); v.dataset.failed = ""; v.dispatchEvent(new Event("error")); return 1; }})()')
    page.wait_for(f'(() => {{ const v = document.querySelector({VIDEO!r}); return !!v && !("failed" in v.dataset) && v.currentTime > 1; }})()')
    page.expect('!document.querySelector("[role=dialog]").textContent.includes("Couldn\'t")')



@journey(onscreen=True)
def a_video_in_the_viewer_follows_the_window(page):
    """With a video open the window is made smaller: the video gets smaller with it, whole and in its own shape."""
    receive_video(page)
    watch_it_open(page)
    page.resize(700, 450)
    page.wait_for(
        f'(() => {{ const v = document.querySelector({VIDEO!r}), b = v.getBoundingClientRect(); return b.top >= 0 && b.bottom <= innerHeight'
        ' && b.height > innerHeight / 2 && Math.abs(b.width / b.height - 360 / 640) < 0.01; })()'
    )

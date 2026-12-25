// Tests of the page, web/play.html, without a browser.
//
// page.rs runs this file. It puts one line in front of it:
//
//   const PAGE = "...";   the whole text of web/play.html
//
// The page's own scripts run here just as they are. What is not real is what is
// around them: a browser that has only the few things the page uses, an engine that
// knows no chess, and a clock that stands still until a test moves it. So waiting
// for half a minute, or sleeping for five, takes no time here.
//
// These tests cannot show how a real browser looks and feels. They make sure that
// mistakes which were found and repaired once do not come back.

"use strict";

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const PAWN_BEFORE_THE_LAST_ROW = "7k/P7/8/8/8/8/8/K7 w - - 0 1";

/** The two parts of the page's scripts that matter here (see the page itself). */
const PART_1 = textBetween('<script id="engine-code">', "</script>");
const PART_3 = textBetween("<script>", "</script>");

function textBetween(before, after) {
  const parts = PAGE.split(before);
  if (parts.length !== 2) throw new Error(`${before} is ${parts.length - 1} times in the page, not once`);
  return parts[1].split(after)[0];
}

// ---- A clock that a test moves by hand ----

function makeClock() {
  let now = 0;
  let lastNumber = 0;
  const timers = new Map();
  const start = (action, ms, every) => { timers.set(++lastNumber, { due: now + ms, action, every }); return lastNumber; };
  return {
    now: () => now,
    setTimeout: (action, ms = 0) => start(action, ms, 0),
    setInterval: (action, ms) => start(action, ms, ms),
    stop: (number) => { timers.delete(number); },
    /** The clock goes on, but nothing else happens: a long search, or a page that is asleep. */
    jump: (ms) => { now += ms; },
    /** Time goes by, and every timer goes off when it is due. */
    async pass(ms) {
      const end = now + ms;
      while (true) {
        const [number, timer] = [...timers].sort(([, a], [, b]) => a.due - b.due)[0] ?? [];
        if (!timer || timer.due > end) break;
        now = Math.max(now, timer.due);
        // A browser does not make up for the times that a repeated timer has missed.
        if (timer.every) timer.due = now + timer.every;
        else timers.delete(number);
        timer.action();
        await everythingStarted();
      }
      now = end;
    },
  };
}

/** Lets everything run that waits for nothing but its turn. */
async function everythingStarted() {
  for (let i = 0; i < 20; i++) await null;
}

// ---- The few things of a browser that the page uses ----

/** Something on the page, such as a button. Also stands in for the window itself. */
class Thing {
  constructor() {
    Object.assign(this, { children: [], parent: null, listeners: [], dataset: {}, attributes: {}, className: "", words: "", open: false });
    this.style = { setProperty(name, value) { this[name] = value; } };
    this.classList = {
      add: (name) => { this.className += " " + name; },
      remove: (name) => { this.className = this.className.split(" ").filter((other) => other !== name).join(" "); },
    };
  }
  get textContent() { return this.words + this.children.map((child) => child.textContent ?? child).join(" "); }
  set textContent(text) { this.children = []; this.words = text; }
  get childNodes() { return this.children; }
  append(...children) {
    for (const child of children) if (child instanceof Thing) child.parent = this;
    this.children.push(...children);
  }
  replaceChildren(...children) { this.textContent = ""; this.append(...children); }
  setAttribute(name, value) { if (name === "class") this.className = value; else this.attributes[name] = String(value); }
  getAttribute(name) { return name === "class" ? this.className : this.attributes[name] ?? null; }
  addEventListener(type, action, first = false) { this.listeners.push({ type, action, first }); }
  is(selector) { return this.className.split(" ").includes(selector.slice(1)); }  // only ".name"
  closest(selector) { return this.is(selector) ? this : this.parent?.closest(selector) ?? null; }
  querySelector(selector) {
    for (const child of this.children) {
      const found = child instanceof Thing ? (child.is(selector) ? child : child.querySelector(selector)) : null;
      if (found) return found;
    }
    return null;
  }
  getBoundingClientRect() { return { left: 0, top: 0, width: 320, height: 320 }; }
  showModal() { this.open = true; }
  close() { this.open = false; }
}

/** A place where a page can keep texts, such as localStorage. */
function makeStorage() {
  const texts = new Map();
  return { getItem: (name) => texts.get(name) ?? null, setItem: (name, text) => { texts.set(name, text); } };
}

/**
 * Stands in for the engine where the page asks it about the rules. It knows none. A
 * move is legal if it is in this list and a piece of the side to move stands there.
 */
function makeReferee() {
  const moves = ["e2e4", "d2d4", "g1f3", "e7e5", "d7d5", "g8f6", "a7a8q", "a7a8r", "a7a8b", "a7a8n", "h8h7"];
  let start, played, pieces, blackToMove;
  function setUp() {
    pieces = {};
    const [rows, turn] = start.split(" ");
    rows.split("/").forEach((row, fromTop) => {
      let file = 0;
      for (const letter of row) {
        if (letter >= "1" && letter <= "8") file += Number(letter);
        else pieces["abcdefgh"[file++] + (8 - fromTop)] = letter;
      }
    });
    blackToMove = turn === "b";
    for (const move of played) {
      const piece = pieces[move.slice(0, 2)];
      delete pieces[move.slice(0, 2)];
      pieces[move.slice(2, 4)] = move[4] ? (blackToMove ? move[4] : move[4].toUpperCase()) : piece;
      blackToMove = !blackToMove;
    }
  }
  const legalMoves = () => moves.filter((move) => {
    const piece = pieces[move.slice(0, 2)];
    return piece && piece > "a" === blackToMove && (!move[4] || piece.toLowerCase() === "p");
  });
  const begin = (position) => { start = position; played = []; setUp(); };
  begin(START);
  return {
    newGame: () => begin(START),
    setPosition: (fen) => {
      if (fen.split(" ")[0].split("/").length !== 8) throw new Error(`'${fen}' is no position`);
      begin(fen);
    },
    position: () => [8, 7, 6, 5, 4, 3, 2, 1]
      .map((row) => [..."abcdefgh"].map((file) => pieces[file + row] ?? "1").join("")).join("/"),
    legalMoves,
    play: (move) => {
      if (!legalMoves().includes(move)) throw new Error(`'${move}' is not a legal move`);
      played.push(move);
      setUp();
      return move;
    },
    undo: () => { played.pop(); setUp(); },
    blackToMove: () => blackToMove,
    inCheck: () => false,
    state: () => "",
    levels: () => ["Beginner", "Easy", "Medium", "Hard", "Full strength"].map((name) => ({ name, words: name + "." })),
  };
}

/**
 * Opens the page in a stand-in for a browser window. It can be given an address and
 * the storage that other windows, or this window earlier on, have left behind.
 */
async function openPage({ hash = "", forAllWindows = makeStorage(), forThisWindow = makeStorage(), more = {} } = {}) {
  const clock = makeClock();
  const window = new Thing();
  const things = {};
  const element = (id) => things[id] ??= new Thing();
  element("promotion").append(element("promotion-choices"));
  element("network-file").dataset.name = "test";

  // The second thread. It only notes what it is asked, and the tests answer for it.
  const threads = [];
  class Worker {
    constructor() { this.questions = []; this.ended = false; threads.push(this); }
    postMessage(message) { if (message.number) this.questions.push(message); }
    terminate() { this.ended = true; }
    says(data) { this.onmessage({ data }); }
  }

  const browser = {
    document: {
      getElementById: element,
      createElement: () => new Thing(),
      createElementNS: () => new Thing(),
      documentElement: Object.assign(new Thing(), { clientWidth: 320 }),
    },
    addEventListener: (type, action) => window.addEventListener(type, action),
    location: { hash },
    localStorage: forAllWindows,
    sessionStorage: forThisWindow,
    performance: { now: clock.now },
    setTimeout: clock.setTimeout,
    clearTimeout: clock.stop,
    setInterval: clock.setInterval,
    clearInterval: clock.stop,
    matchMedia: () => ({ matches: true }),  // the player wants no animations
    atob: () => "",
    URL: { createObjectURL: () => "", revokeObjectURL: () => {} },
    Blob: class {},
    Worker,
    WebAssembly: { validate: () => true },
    console: { warn: () => {} },
    ...more,
  };
  // The page's scripts, with the stand-ins under the names of the real things. At the
  // end there is a way to look inside: see("game.moves") says what `game.moves` is.
  const run = new Function(...Object.keys(browser), "referee_for_tests", `${PART_1}
    connectToTal = async () => referee_for_tests;
    ${PART_3}
    return (text) => eval(text);`);
  const see = run(...Object.values(browser), makeReferee());
  await everythingStarted();

  // ---- What a player does ----

  const button = (square) => see("squareButtons").find((other) => other.dataset.square === square);
  const middleOf = (square) => {
    const cell = see("squareButtons").indexOf(button(square));
    return { clientX: (cell % 8) * 40 + 20, clientY: Math.floor(cell / 8) * 40 + 20 };
  };
  /** Reports something the way a browser does: from the window to the target, and back. */
  function report(type, target, details = {}) {
    let stopped = false;
    const event = { type, target, preventDefault: () => {}, stopPropagation: () => { stopped = true; }, ...details };
    const way = [];
    for (let thing = target; thing; thing = thing.parent) way.push(thing);
    way.push(window);
    const tell = (thing, first) => {
      if (stopped) return;
      for (const listener of thing.listeners) if (listener.type === type && listener.first === first) listener.action(event);
    };
    for (const thing of [...way].reverse()) tell(thing, true);
    for (const thing of way) tell(thing, false);
  }
  let pressedOn = null;
  const mouse = {
    press: (square, details) => {
      pressedOn = button(square);
      report("pointerdown", pressedOn, { ...middleOf(square), pointerType: "mouse", button: 0, buttons: 1, ctrlKey: false, ...details });
    },
    moveTo: (square, buttons = 1) => report("pointermove", button(square), { ...middleOf(square), buttons }),
    // After a release the browser also reports a click: on the square, if it is the one
    // that was pressed, and otherwise on the board, which is what the two have in common.
    letGoOn: (square) => {
      report("pointerup", button(square), { ...middleOf(square), buttons: 0 });
      report("click", pressedOn === button(square) ? pressedOn : element("board"));
    },
    click: (square) => { mouse.press(square); mouse.letGoOn(square); },
  };

  return {
    see, clock, element, threads, mouse, report,
    document: browser.document,
    pressKey: (key) => report("keydown", element("board"), { key }),
    movesPlayed: () => see("game.moves.map((move) => move.uci).join(' ')"),
    aPieceIsHeld: () => element("board").querySelector(".held") !== null,
    /** Tal's answer from the second thread to the last question that it got. */
    talPlays: async (move, details = {}) => {
      const thread = threads.at(-1);
      const { number } = thread.questions.at(-1);
      thread.says({ found: { number, move, kind: "cp", score: 0, depth: 9, positions: 1000, ms: 100, ...details } });
      await clock.pass(600);
    },
  };
}

// ---- How the tests say what they expect ----

function equal(seen, expected, what) {
  if (seen !== expected) throw new Error(`${what}: expected ${JSON.stringify(expected)}, but it is ${JSON.stringify(seen)}`);
}
function between(seen, least, most, what) {
  if (!(seen >= least && seen <= most)) throw new Error(`${what}: expected ${least} to ${most}, but it is ${seen}`);
}
/** The place on the page with this name must contain all of these words. */
function says(page, id, ...expected) {
  const text = page.element(id).textContent;
  for (const words of expected) if (!text.includes(words)) throw new Error(`"${words}" is not in "${text}"`);
}

// ---- Tests: how long Tal thinks at full strength ----

/**
 * Tal's thinking as the page prepares it, with an engine whose speed the test knows.
 * `looksAt` is how many positions it looks at in a millisecond. If `sleeps` is set,
 * the page falls asleep for so many milliseconds during the next search.
 */
async function prepare({ looksAt, sleeps = 0, coarseClock = 1, mostPositions = Infinity }) {
  const clock = makeClock();
  const engine = {
    ...makeReferee(),
    looksAt, sleeps, searches: 0,
    loadNetwork: () => {},
    setMemory: () => {},
    levelMove: (level, allowed) => {
      const positions = Math.min(allowed, mostPositions);
      clock.jump(positions / engine.looksAt + engine.sleeps);
      engine.sleeps = 0;
      engine.searches++;
      return { move: "e2e4", kind: "cp", score: 0, depth: 9, positions };
    },
  };
  const now = () => Math.floor(clock.now() / coarseClock) * coarseClock;
  const prepareToThink = new Function("performance", "engine", `${PART_1}
    connectToTal = async () => engine;
    return prepareToThink;`)({ now }, engine);
  const think = await prepareToThink();
  const timeToGetReady = clock.now();
  const answer = (ms = 3000) => {
    const began = clock.now();
    const found = think({ number: 1, start: START, moves: ["e2e4", "e7e5"], level: 4, seed: 0, ms });
    return { ...found, reallyTook: clock.now() - began };
  };
  return { engine, answer, timeToGetReady };
}

/** At 2,000 positions in a millisecond, 3 seconds are enough for 6 million. */
function thoughtForThreeSeconds(found, what) {
  between(found.positions, 5_400_000, 6_600_000, `positions, ${what}`);
  between(found.reallyTook, 2_700, 3_300, `milliseconds, ${what}`);
}

const TESTS = {
  "a page that slept during a search leaves Tal as strong as before": async () => {
    const tal = await prepare({ looksAt: 2000 });
    thoughtForThreeSeconds(tal.answer(), "before");
    for (const minutes of [0.5, 5, 600]) {
      tal.engine.sleeps = minutes * 60_000;
      tal.answer();
      for (const move of [1, 2, 3]) thoughtForThreeSeconds(tal.answer(), `move ${move} after ${minutes} minutes of sleep`);
    }
  },

  "a page that slept while it was loading leaves Tal as strong as ever": async () => {
    const tal = await prepare({ looksAt: 2000, sleeps: 8000 });
    for (const move of [1, 2, 3]) thoughtForThreeSeconds(tal.answer(), `move ${move}`);
  },

  "Tal gets used to a device that becomes slower or faster": async () => {
    const tal = await prepare({ looksAt: 2000 });
    tal.answer();
    tal.engine.looksAt = 200;
    tal.answer();  // this one takes too long: nobody could know
    for (const move of [2, 3, 4]) between(tal.answer().reallyTook, 2_700, 3_300, `milliseconds, move ${move} on the slow device`);
    tal.engine.looksAt = 2000;
    for (const move of [1, 2, 3]) thoughtForThreeSeconds(tal.answer(), `move ${move} on the fast device`);
  },

  "without a second thread a slow device does not stand still for long": async () => {
    for (const looksAt of [50, 100, 400, 2000]) {
      const tal = await prepare({ looksAt });
      between(tal.timeToGetReady, 50, 400, `milliseconds to get ready at ${looksAt} positions per millisecond`);
      tal.engine.sleeps = 60_000;
      tal.answer(400);
      for (const move of [1, 2, 3]) between(tal.answer(400).reallyTook, 200, 600, `milliseconds, move ${move} at ${looksAt}`);
    }
  },

  "a clock that only shows tenths of a second does not make Tal think for ages": async () => {
    for (const looksAt of [300, 2000, 9000]) {
      const tal = await prepare({ looksAt, coarseClock: 100 });
      between(tal.timeToGetReady, 0, 1_000, `milliseconds to get ready at ${looksAt} positions per millisecond`);
      for (const move of [1, 2, 3]) between(tal.answer().reallyTook, 1_500, 4_500, `milliseconds, move ${move} at ${looksAt}`);
    }
  },

  "Tal does not look twice when there is nothing more to find": async () => {
    const tal = await prepare({ looksAt: 2000, mostPositions: 19_000 });  // such as with only one legal move
    tal.engine.searches = 0;
    equal(tal.answer().positions, 19_000, "positions");
    equal(tal.engine.searches, 1, "searches");
  },

  // ---- Tests: the mouse ----

  "a piece can be moved by dragging it and by clicking": async () => {
    const page = await openPage();
    page.mouse.press("e2");
    page.mouse.moveTo("e3");
    equal(page.aPieceIsHeld(), true, "a piece is held");
    page.mouse.letGoOn("e4");
    equal(page.movesPlayed(), "e2e4", "moves after the drag");
    await page.talPlays("e7e5");
    page.mouse.click("d2");
    page.mouse.click("d4");
    equal(page.movesPlayed(), "e2e4 e7e5 d2d4", "moves after the clicks");
  },

  "Escape gives up a drag, wherever the piece is let go then": async () => {
    const page = await openPage();
    for (const square of ["e4", "e2", "h5"]) {
      page.mouse.press("e2");
      page.mouse.moveTo("e3");
      page.pressKey("Escape");
      equal(page.aPieceIsHeld(), false, "a piece is held after Escape");
      page.mouse.moveTo("e4");
      equal(page.aPieceIsHeld(), false, "a piece is held when the mouse goes on");
      page.mouse.letGoOn(square);
      await page.clock.pass(10);
      equal(page.movesPlayed(), "", `moves after letting go on ${square}`);
      equal(page.see("selected"), null, "selected square");
    }
    // Escape can also come before the mouse has moved.
    page.mouse.press("e2");
    page.pressKey("Escape");
    page.mouse.moveTo("e4");
    equal(page.aPieceIsHeld(), false, "a piece is held after an early Escape");
    page.mouse.letGoOn("e4");
    equal(page.movesPlayed(), "", "moves after an early Escape");
    // The next drag is an ordinary one again.
    page.mouse.press("e2");
    page.mouse.moveTo("e3");
    page.mouse.letGoOn("e4");
    equal(page.movesPlayed(), "e2e4", "moves after the next drag");
  },

  "a piece does not stick to a mouse whose button is up": async () => {
    const page = await openPage();
    // The button was let go, but nobody has said so.
    page.mouse.press("e2");
    page.mouse.moveTo("e3");
    page.mouse.moveTo("e4", 0);
    await page.clock.pass(200);
    equal(page.aPieceIsHeld(), false, "a piece is held");
    page.mouse.click("e4");
    equal(page.movesPlayed(), "", "moves");
    // The same, and the next press comes at once.
    page.mouse.press("e2");
    page.mouse.moveTo("e3");
    page.mouse.click("e4");
    equal(page.movesPlayed(), "", "moves after a press right away");
  },

  "a quick drop counts even if the last movement says that the button is up": async () => {
    const page = await openPage();
    page.mouse.press("e2");
    page.mouse.moveTo("e3");
    page.mouse.moveTo("e4", 0);
    await page.clock.pass(20);
    page.mouse.letGoOn("e4");
    equal(page.movesPlayed(), "e2e4", "moves");
  },

  "a press with Ctrl held down picks up nothing": async () => {
    const page = await openPage();
    page.mouse.press("e2", { ctrlKey: true });  // opens a menu on a Mac
    page.mouse.moveTo("e4");
    equal(page.aPieceIsHeld(), false, "a piece is held");
  },

  "a double click on the last row neither closes the box nor chooses a piece": async () => {
    const page = await openPage({ hash: "#fen=" + PAWN_BEFORE_THE_LAST_ROW.replaceAll(" ", "_") });
    const box = page.element("promotion"), queen = () => page.element("promotion-choices").children[0];
    await page.clock.pass(5000);
    page.mouse.click("a7");
    page.mouse.click("a8");
    equal(box.open, true, "the box is open");
    await page.clock.pass(200);
    page.report("click", box);  // the second click lands beside the box,
    equal(box.open, true, "the box is open after a second click beside it");
    page.report("click", queen());  // or right on a piece
    equal(box.open, true, "the box is open after a second click on a piece");
    equal(page.movesPlayed(), "", "moves");
    // Later clicks do what they always did.
    await page.clock.pass(400);
    page.report("click", box);
    equal(box.open, false, "the box is open after a click beside it");
    page.mouse.click("a7");
    page.mouse.click("a8");
    await page.clock.pass(500);
    page.report("click", queen());
    equal(page.movesPlayed(), "a7a8q", "moves after choosing the queen");
  },

  // ---- Tests: the second thread ----

  "a thread that ends without a word is replaced, and the second time the page says so": async () => {
    const page = await openPage();
    page.threads[0].says({ ready: true });
    page.mouse.click("e2");
    page.mouse.click("e4");
    equal(page.threads[0].questions.length, 1, "questions to the first thread");
    await page.clock.pass(25_000);
    equal(page.threads.length, 1, "threads after 25 seconds");
    await page.clock.pass(10_000);
    equal(page.threads.length, 2, "threads after 35 seconds");
    equal(page.threads[0].ended, true, "the first thread was ended");
    equal(page.threads[1].questions.length, 1, "questions to the second thread");
    await page.clock.pass(35_000);
    equal(page.see("question"), null, "what Tal is thinking about");
    says(page, "status", "Tal has stopped working.", "It has not answered for 30 seconds.");
  },

  "a second thread that answers after the first one was silent goes on with the game": async () => {
    const page = await openPage();
    page.threads[0].says({ ready: true });
    page.mouse.click("e2");
    page.mouse.click("e4");
    await page.clock.pass(35_000);
    await page.talPlays("e7e5");
    equal(page.movesPlayed(), "e2e4 e7e5", "moves");
    equal(page.see("trouble"), "", "trouble");
    await page.clock.pass(100_000);
    equal(page.threads.length, 2, "threads long after the answer");
  },

  "a page that was asleep does not blame the thread": async () => {
    const page = await openPage();
    // Asleep while the thread was getting ready ...
    page.clock.jump(600_000);
    await page.clock.pass(2_000);
    equal(page.see("threadWorks"), null, "whether the thread works");
    page.threads[0].says({ ready: true });
    equal(page.see("threadWorks"), true, "whether the thread works");
    // ... and twice while Tal was thinking.
    page.mouse.click("e2");
    page.mouse.click("e4");
    for (const nap of [1, 2]) {
      await page.clock.pass(1_000);
      page.clock.jump(600_000);
      await page.clock.pass(2_000);
      equal(page.threads.length, 1, `threads after nap ${nap}`);
    }
    await page.talPlays("e7e5");
    equal(page.movesPlayed(), "e2e4 e7e5", "moves");
  },

  "a browser that forbids the second thread without a word is noticed": async () => {
    const page = await openPage();
    await page.clock.pass(20_000);
    equal(page.see("threadWorks"), false, "whether the thread works");
  },

  // ---- Tests: the saved game ----

  "a position in the address does not touch the saved game": async () => {
    const forAllWindows = makeStorage(), forThisWindow = makeStorage();
    let page = await openPage({ forAllWindows, forThisWindow });
    page.mouse.click("e2");
    page.mouse.click("e4");
    await page.talPlays("e7e5");

    page = await openPage({ forAllWindows, forThisWindow, hash: "#fen=" + PAWN_BEFORE_THE_LAST_ROW.replaceAll(" ", "_") });
    equal(page.see("game.start"), PAWN_BEFORE_THE_LAST_ROW, "the position from the address");
    page.see("playMove('a7a8q', false)");
    page.element("flip").listeners[0].action();

    for (const window of [forThisWindow, makeStorage()]) {  // the same window, and a new one
      page = await openPage({ forAllWindows, forThisWindow: window });
      equal(page.movesPlayed(), "e2e4 e7e5", "moves of the saved game");
    }
    // An address with a mistake in it is no test position. The real game goes on.
    page = await openPage({ forAllWindows, forThisWindow, hash: "#fen=nonsense" });
    page.mouse.click("d2");
    page.mouse.click("d4");
    page = await openPage({ forAllWindows, forThisWindow });
    equal(page.movesPlayed(), "e2e4 e7e5 d2d4", "moves after an address with a mistake");
  },

  "two windows keep two games": async () => {
    const forAllWindows = makeStorage(), first = makeStorage(), second = makeStorage();
    const play = async (forThisWindow, from, to) => {
      const page = await openPage({ forAllWindows, forThisWindow });
      page.see("newGame(false)");
      page.mouse.click(from);
      page.mouse.click(to);
    };
    await play(first, "e2", "e4");
    await play(second, "d2", "d4");
    const after = async (forThisWindow) => (await openPage({ forAllWindows, forThisWindow })).movesPlayed();
    equal(await after(first), "e2e4", "moves in the first window after a reload");
    equal(await after(second), "d2d4", "moves in the second window after a reload");
    equal(await after(makeStorage()), "d2d4", "moves in a new window: the latest game");
  },

  // ---- Tests: the slider and the buttons under the board ----

  "the slider chooses the level, shows its name, and the level is remembered": async () => {
    const storage = makeStorage();
    const page = await openPage({ forAllWindows: storage });
    const slider = page.element("level");
    equal(page.see("level"), 1, "the level of a new page");
    equal(Number(slider.value), 1, "where the slider stands on a new page");
    equal(Number(slider.max), 4, "the last stop of the slider");
    says(page, "level-name", "Easy");
    equal(page.element("level-stops").children.length, 5, "marks under the slider");
    says(page, "level-lowest", "Beginner");
    says(page, "level-highest", "Full strength");

    // While the knob is dragged the browser reports "input", and "change" at the end.
    slider.value = "3";
    page.report("input", slider);
    equal(page.see("level"), 3, "the level while the knob is dragged");
    says(page, "level-name", "Hard");
    says(page, "level-words", "Hard.");
    equal(slider.getAttribute("aria-valuetext"), "Hard", "the name of the level that a screen reader hears from the slider");
    equal(slider.style["--at"], "0.75", "how far the line is filled");
    equal(JSON.parse(storage.getItem("tal-play")).level, 3, "the saved level, right after the knob has moved");
    page.report("change", slider);
    equal(page.see("level"), 3, "the level when the knob is let go");
    // A browser may also report nothing but the end.
    slider.value = "2";
    page.report("change", slider);
    equal(page.see("level"), 2, "the level when only the end is reported");
    slider.value = "3";
    page.report("change", slider);

    // Something that is no level changes nothing.
    for (const nonsense of ["7", "-1", "x"]) {
      slider.value = nonsense;
      page.report("input", slider);
      equal(page.see("level"), 3, `the level after the slider said "${nonsense}"`);
    }

    // The level is saved with the game, and the next page shows it on the slider.
    page.mouse.click("e2");
    page.mouse.click("e4");
    const next = await openPage({ forAllWindows: storage });
    equal(next.see("level"), 3, "the level on the next page");
    equal(Number(next.element("level").value), 3, "where the slider stands on the next page");
    says(next, "level-name", "Hard");
  },

  "in the middle of a game a new game has to be asked for twice": async () => {
    const page = await openPage();
    page.threads[0].says({ ready: true });
    const white = page.element("new-white");
    const black = page.element("new-black");

    // Before the first move there is nothing to give up.
    page.report("click", black);
    equal(page.see("game.playerIsBlack"), true, "a new game as Black at once, before any move");
    page.report("click", white);
    equal(page.see("game.playerIsBlack"), false, "and as White again");

    page.mouse.click("e2");
    page.mouse.click("e4");
    await page.talPlays("e7e5");
    page.report("click", black);
    equal(page.movesPlayed(), "e2e4 e7e5", "the game after the first press");
    says(page, "new-game-words", "Give up?");
    equal(black.className.includes("sure"), true, "the pressed button is marked");
    equal(black.getAttribute("aria-label"), "Give up this game? Press again for a new game as Black.", "the name of the button that waits");
    equal(black.title, "Give up this game? Press again.", "the tip on the button that waits");

    // The other button takes over: only one of the two waits.
    page.report("click", white);
    equal(page.movesPlayed(), "e2e4 e7e5", "the game after a press on the other button");
    equal(black.className.includes("sure"), false, "the first button is calm again");
    equal(black.getAttribute("aria-label"), "New game as Black", "the name of the first button again");
    equal(black.title, "New game as Black", "the tip on the first button again");
    equal(white.className.includes("sure"), true, "the second one is marked");

    // Nobody presses again. The button waits for ten seconds: a screen reader needs
    // some of them just to read the question out. Then everything is as before.
    await page.clock.pass(8000);
    says(page, "new-game-words", "Give up?");
    equal(white.className.includes("sure"), true, "the mark after eight seconds");
    await page.clock.pass(2100);
    says(page, "new-game-words", "New game");
    equal(white.className.includes("sure"), false, "the mark after ten seconds");
    equal(page.movesPlayed(), "e2e4 e7e5", "the game after ten seconds");

    // Two presses on the same button give up the game.
    page.report("click", black);
    page.report("click", black);
    equal(page.movesPlayed(), "", "the moves of the new game");
    equal(page.see("game.playerIsBlack"), true, "the new game is played as Black");
    says(page, "new-game-words", "New game");
  },

  "a button that waits for its second press stops asking when there is nothing left to give up": async () => {
    const playing = async () => {
      const page = await openPage();
      page.threads[0].says({ ready: true });
      page.mouse.click("e2");
      page.mouse.click("e4");
      await page.talPlays("e7e5");
      return page;
    };
    const waits = (page, button) => page.element("new-game-words").textContent === "Give up?" && button.className.includes("sure");

    // The game ends while the button waits: Tal's answer is checkmate.
    let page = await playing();
    let black = page.element("new-black");
    page.mouse.click("d2");
    page.mouse.click("d4");
    page.report("click", black);
    equal(waits(page, black), true, "the button waits while Tal is thinking");
    page.see("referee").state = () => "checkmate";
    await page.talPlays("d7d5");
    says(page, "status", "Checkmate.");
    says(page, "new-game-words", "New game");
    equal(black.className.includes("sure"), false, "the mark when the game is over");
    equal(black.getAttribute("aria-label"), "New game as Black", "the name of the button when the game is over");
    // When a game is over, one press is enough.
    page.report("click", black);
    equal(page.movesPlayed(), "", "the moves after one press when the game is over");
    equal(page.see("game.playerIsBlack"), true, "the new game is played as Black");
    equal(waits(page, black), false, "the button waits after that press");

    // Tal stops working while the button waits.
    page = await playing();
    const white = page.element("new-white");
    page.mouse.click("d2");
    page.mouse.click("d4");
    page.report("click", white);
    equal(waits(page, white), true, "the button waits while Tal is thinking");
    for (const attempt of [1, 2]) page.threads.at(-1).says({ problem: "it broke" });
    says(page, "status", "Tal has stopped working.");
    says(page, "new-game-words", "New game");
    equal(white.className.includes("sure"), false, "the mark when Tal has stopped");
    equal(page.element("undo").disabled, true, "undo is switched off when Tal has stopped");
    page.report("click", white);
    equal(page.movesPlayed(), "", "the moves after one press when Tal has stopped");
    says(page, "status", "Your move.");

    // The player takes back the only move while the button waits.
    page = await playing();
    black = page.element("new-black");
    page.report("click", black);
    equal(waits(page, black), true, "the button waits after the first press");
    page.report("click", page.element("undo"));
    equal(page.movesPlayed(), "", "the moves after undo");
    says(page, "new-game-words", "New game");
    equal(black.className.includes("sure"), false, "the mark when no move is left to take back");
  },

  "undo is offered only when there is a move to take back, and a flipped board is remembered": async () => {
    const storage = makeStorage();
    const page = await openPage({ forAllWindows: storage });
    page.threads[0].says({ ready: true });
    const undo = page.element("undo");
    equal(undo.disabled, true, "undo is switched off before the first move");
    page.mouse.click("e2");
    page.mouse.click("e4");
    equal(undo.disabled, false, "undo is switched off after the player's move");
    await page.talPlays("e7e5");
    page.report("click", undo);
    equal(page.movesPlayed(), "", "the moves after undo");
    equal(undo.disabled, true, "undo is switched off when nothing is left to take back");

    page.report("click", page.element("flip"));
    equal(page.see("flipped"), true, "the board is flipped after a press");
    equal(page.see("squareInCell(0)"), "h1", "the square at the top left of a flipped board");
    const next = await openPage({ forAllWindows: storage });
    equal(next.see("flipped"), true, "the board is flipped on the next page");
  },

  "Tal is asked at the level that the slider shows": async () => {
    const page = await openPage();
    page.threads[0].says({ ready: true });
    const slider = page.element("level");
    slider.value = "3";
    page.report("input", slider);
    page.mouse.click("e2");
    page.mouse.click("e4");
    equal(page.threads[0].questions.at(-1).level, 3, "the level in the question to Tal");
  },

  "a finger that scrolls the page and starts on the slider leaves the level as it was": async () => {
    const storage = makeStorage();
    const page = await openPage({ forAllWindows: storage });
    const slider = page.element("level");
    const saved = () => JSON.parse(storage.getItem("tal-play")).level;
    const finger = (type) => page.report(type, slider, { pointerType: "touch" });
    // The finger comes down on the right end of the slider. The browser moves the knob
    // there at once, and only then takes the finger for scrolling the page.
    finger("pointerdown");
    slider.value = "4";
    page.report("input", slider);
    finger("pointercancel");
    equal(page.see("level"), 1, "the level after the finger has scrolled the page");
    equal(Number(slider.value), 1, "where the slider stands after that");
    says(page, "level-name", "Easy");
    equal(saved(), 1, "the saved level after that");
    // Should the browser still report the end of a movement, nothing has moved by then.
    page.report("change", slider);
    equal(page.see("level"), 1, "the level after the end was reported");

    // A finger that drags the knob along the line, or taps on the line, chooses a level.
    finger("pointerdown");
    slider.value = "3";
    page.report("input", slider);
    finger("pointerup");
    page.report("change", slider);
    equal(page.see("level"), 3, "the level after a drag along the line");
    equal(saved(), 3, "the saved level after the drag");
    // The next finger that scrolls goes back to this level, not to an older one.
    finger("pointerdown");
    slider.value = "0";
    page.report("input", slider);
    finger("pointercancel");
    equal(page.see("level"), 3, "the level after a second finger has scrolled the page");
    equal(saved(), 3, "the saved level after that");
  },

  "the box for choosing a piece stays inside the window": async () => {
    for (const [what, windowWidth, boardLeft, boardWidth, boxWidth, expectedLeft] of [
      // A low window: the board is at the left edge, and the box is wider than the board.
      ["a low window", 568, 8, 272, 388, 8],
      ["a wide window, the box over the middle of the board", 1280, 249, 458, 388, 284],
      ["a narrow window, the board in its middle", 320, 16, 288, 284, 18],
    ]) {
      const page = await openPage({ hash: "#fen=" + PAWN_BEFORE_THE_LAST_ROW.replaceAll(" ", "_") });
      const box = page.element("promotion");
      // Before it is moved, the browser puts the box in the middle of the window.
      const inTheMiddle = (windowWidth - boxWidth) / 2;
      page.document.documentElement.clientWidth = windowWidth;
      page.element("board").getBoundingClientRect = () => ({ left: boardLeft, top: 8, width: boardWidth, height: boardWidth });
      box.getBoundingClientRect = () => ({ left: inTheMiddle, top: 60, width: boxWidth, height: 150 });
      page.mouse.click("a7");
      page.mouse.click("a8");
      equal(box.open, true, `the box is open (${what})`);
      const moved = /^translateX\((-?[0-9.]+)px\)$/.exec(box.style.transform);
      equal(inTheMiddle + Number(moved?.[1]), expectedLeft, `the left edge of the box (${what})`);
    }
  },

  // ---- Tests: words ----

  "the small print counts the moves to checkmate from the position on the board": async () => {
    for (const [score, words] of [
      [1, "score: checkmate. It"],
      [2, "checkmate for Tal in 1 move."],
      [4, "checkmate for Tal in 3 moves."],
      [-1, "checkmate for you in 1 move."],
      [-3, "checkmate for you in 3 moves."],
    ]) {
      const page = await openPage();
      page.threads[0].says({ ready: true });
      page.mouse.click("e2");
      page.mouse.click("e4");
      await page.talPlays("e7e5", { kind: "mate", score });
      says(page, "tal-says", words);
    }
  },

  "the line about the sizes keeps the name of the network in one piece": async () => {
    const page = await openPage();
    says(page, "sizes", "the program", "the network", "(test)", "loads nothing from the internet");
    equal(page.element("sizes").querySelector(".whole")?.textContent, "(test)", "the piece that is not broken over two lines");
  },

  "a browser without WebAssembly is told what may be the reason, and is shown nothing that cannot work": async () => {
    const mark = (page) => page.document.documentElement.className.trim();
    for (const WebAssembly of [undefined, { validate: () => false }]) {
      const page = await openPage({ more: { WebAssembly } });
      says(page, "status", "too old", "WebAssembly", "Lockdown Mode");
      // The board, the buttons, the slider and the list of moves cannot work there. The
      // page gets a mark, and its styles leave out whatever is on a page with that mark.
      equal(mark(page), "no-tal", "the mark on a page that cannot run Tal");
    }
    equal(mark(await openPage()), "", "the mark on a page that runs Tal");
    equal(/\.no-tal\s+:is\(([^)]*)\)\s*\{\s*display:\s*none;?\s*\}/.exec(PAGE)?.[1], ".board, .tools, .tal-says, .panel", "what the styles leave out on a page with the mark");
  },

  // What follows is written in the page itself and not set by its scripts, so the test
  // reads it there. A screen reader reads out a place marked aria-live="polite" when
  // its words change, and says nothing about a place marked aria-live="off".
  "a screen reader hears the question \"Give up?\", and hears the name of the level only once": async () => {
    const tag = (id) => new RegExp(`<\\w+\\s[^>]*\\bid="${id}"[^>]*>`).exec(PAGE)?.[0] ?? "";
    const live = (id) => /\saria-live="([a-z]+)"/.exec(tag(id))?.[1] ?? null;
    equal(live("new-game-words"), "polite", "aria-live of the words that turn into the question");
    equal(live("level-name"), "off", "aria-live of the name of the level, which the slider says itself");
  },
};

(async () => {
  const say = typeof print === "function" ? print : console.log;
  let failed = 0;
  for (const [name, test] of Object.entries(TESTS)) {
    try {
      await test();
      say(`ok    ${name}`);
    } catch (problem) {
      failed++;
      say(`FAIL  ${name}\n      ${problem.message}`);
    }
  }
  const count = Object.keys(TESTS).length;
  say(failed ? `${failed} of ${count} tests of the page failed` : `all ${count} tests of the page passed`);
})();

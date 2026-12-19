import metalSheet from "#lib/assets/turbine.webp";
import fireSheet from "#lib/assets/turbine-fire.webp";
import lampPicture from "#lib/assets/turbine-lamp.webp";

/**
 * The turbine. Each movement has one cause, and each state has a light of its own:
 * - ready: dark and still;
 * - listening: the whole rim lights up at once, and the voice opens the blades. Nothing turns;
 * - working: the fan turns, and a short light runs round the rim with it;
 * - an answer: the blades stand half open, with a steady glow;
 * - loading: only the light on the rim runs round, slowly;
 * - failed: the rim flashes red twice and stays dim.
 */

export type Mood =
  | "loading"
  | "ready"
  | "listening"
  | "working"
  | "answer"
  | "failed"
  | "stopped";

const SHEET = { rows: 20, cols: 12, cell: 192 };
const BLADES = 8;
const TURN = Math.PI * 2;
const STEP = TURN / BLADES;
/** The inner edge of the ring, as a share of the picture. Inside it the fan turns; the ring never does. */
const INSIDE = 0.366;
/** One turn a second at work. */
const CRUISE = TURN;
/** How long the fan takes to run down, in seconds, give or take a blade. */
const RUN_DOWN = 0.55;
/** How much of the rim the running light covers. */
const ARC = 0.42;

/** A value that follows its target without a jerk and never swings past it. */
class Follower {
  value = 0;
  private speed = 0;

  /** Puts it somewhere, at rest. */
  rest(value: number) {
    this.value = value;
    this.speed = 0;
  }

  /** `up` and `down` are how quickly it follows: it is most of the way there after about 3 / quickness seconds. */
  step(target: number, up: number, down: number, dt: number) {
    const quickness = target > this.value ? up : down;
    const away = this.value - target;
    const push = (this.speed + quickness * away) * dt;
    const fade = Math.exp(-quickness * dt);
    this.speed = (this.speed - quickness * push) * fade;
    this.value = target + (away + push) * fade;
  }

  get still() {
    return Math.abs(this.speed) < 0.002;
  }
}

interface RunDown {
  from: number;
  /** The speed it began with. */
  pace: number;
  since: number;
  /** In seconds. */
  takes: number;
}

export class Motion {
  /** How far the fan has turned, clockwise. */
  angle = 0;
  /** Where the front of the running light is, clockwise from the top. */
  front = 0;
  private readonly blades = new Follower();
  private readonly flame = new Follower();
  private readonly whole = new Follower();
  private readonly runner = new Follower();
  private readonly voice = new Follower();
  private readonly pace = new Follower();
  private down: RunDown | null = null;
  /** How fast the light runs round. It keeps going while it fades. */
  private lap = 0;
  private mood: Mood = "stopped";
  private since = 0;
  private loudest = 0;

  get open() {
    return this.blades.value;
  }

  get fire() {
    return this.flame.value;
  }

  /** The light on the whole rim. */
  get rim() {
    return this.whole.value;
  }

  /** The light that runs round the rim. */
  get run() {
    return this.runner.value;
  }

  get red() {
    return this.mood === "failed";
  }

  /** Nothing is moving, so there is nothing to draw. */
  get still() {
    return (
      this.pace.value === 0 &&
      this.runner.value < 0.004 &&
      [this.blades, this.flame, this.whole].every((f) => f.still) &&
      !(this.red && this.since < 1.5)
    );
  }

  /** How fast the light on the rim runs now. */
  private pickLap() {
    if (this.mood === "loading") {
      this.lap = TURN * 0.6;
    } else if (this.pace.value > 0) {
      // faster than the blades, so it overtakes them
      this.lap = this.pace.value * 1.45;
    }
  }

  /** Moves on by `dt` seconds. `level` is how loud it is now, from 0 to 1. */
  step(dt: number, mood: Mood, level: number) {
    this.since = mood === this.mood ? this.since + dt : 0;
    this.mood = mood;
    this.turn(dt, mood === "working");
    this.hear(dt, mood === "listening" ? level : 0);
    const voice = this.voice.value;
    const spin = this.pace.value / CRUISE;

    let [open, fire, rim, run] = [0, 0, 0, 0];
    if (mood === "loading") {
      [fire, run] = [0.1, 0.9];
    } else if (mood === "ready") {
      fire = 0.12;
    } else if (mood === "listening") {
      [open, fire, rim] = [0.5 + 0.5 * voice, 0.55 + 0.45 * voice, 1];
    } else if (mood === "working") {
      [open, fire, run] = [0.55, 1, 1];
    } else if (mood === "answer") {
      [open, fire] = [0.6, 0.6];
    } else if (mood === "failed") {
      const flashes = this.since < 0.8 && this.since % 0.4 < 0.2;
      rim = flashes ? 1 : 0.6;
    }
    // the blades close as the fan runs down, and not while it still turns fast
    open = Math.max(open, 0.5 * spin);
    const talks = mood === "listening";
    this.blades.step(open, talks ? 42 : 18, talks ? 22 : 16, dt);
    this.flame.step(fire, talks ? 50 : 24, talks ? 24 : 20, dt);
    this.whole.step(rim, 60, 26, dt);
    this.runner.step(run, 30, 14, dt);

    if (this.run < 0.004 && run === 0) {
      this.front = 0;
    } else {
      this.pickLap();
      this.front += this.lap * dt;
    }
  }

  /** Follows the voice syllable by syllable, whether someone talks loudly or softly. */
  private hear(dt: number, level: number) {
    this.loudest = Math.max(level, this.loudest * Math.exp(-dt / 4), 0.25);
    const quiet = this.loudest * 0.45;
    const now = Math.max(level - quiet, 0) / (this.loudest - quiet);
    this.voice.step(now, 70, 24, dt);
  }

  private turn(dt: number, busy: boolean) {
    if (busy) {
      this.down = null;
    } else if (this.pace.value === 0) {
      return;
    }
    if (this.down) {
      this.runDown(this.down, dt);
      return;
    }
    this.pace.step(CRUISE, 13, 13, dt);
    const speed = this.pace.value;
    this.angle += speed * dt;
    if (!busy && speed > CRUISE * 0.8) {
      // the blade's place nearest to where it would come to rest
      const rest =
        Math.round((this.angle + (speed * RUN_DOWN) / 2) / STEP) * STEP;
      this.down = {
        from: this.angle,
        pace: speed,
        since: 0,
        takes: (2 * (rest - this.angle)) / speed,
      };
    }
  }

  private runDown(down: RunDown, dt: number) {
    down.since += dt;
    const part = down.since / down.takes;
    if (part >= 1) {
      this.angle = 0;
      this.pace.rest(0);
      this.down = null;
      return;
    }
    const gone = part / 2 + Math.sin(Math.PI * part) / TURN;
    this.angle = down.from + down.pace * down.takes * gone;
    this.pace.rest((down.pace * (1 + Math.cos(Math.PI * part))) / 2);
  }

  /** The angles to draw on top of each other, so fast blades smear as they would on film. */
  smear(): number[] {
    const sweep = (this.pace.value / 60) * 1.6;
    const n = Math.min(Math.ceil(sweep / 0.03), 6);
    return Array.from({ length: Math.max(n, 1) }, (_, i) =>
      n > 1 ? this.angle - (sweep * i) / (n - 1) : this.angle
    );
  }
}

const ORANGE = "rgb(255 106 26)";
const RED = "rgb(255 26 26)";

/** Where the light that runs round the rim is, and how strong. */
function runner(pen: CanvasRenderingContext2D, motion: Motion, side: number) {
  const middle = side / 2;
  const tail = pen.createConicGradient(
    motion.front - TURN / 4 - TURN * ARC,
    middle,
    middle
  );
  tail.addColorStop(0, "rgb(255 106 26 / 0)");
  tail.addColorStop(ARC * 0.5, "rgb(255 106 26 / 0.85)");
  tail.addColorStop(ARC * 0.94, "rgb(255 190 120)");
  tail.addColorStop(ARC, "rgb(255 190 120 / 0)");
  return tail;
}

/** Loads the pictures, then gives the function that draws a `Motion` onto a canvas. */
export async function painter() {
  const [metal, fire, lamp] = await Promise.all(
    [metalSheet, fireSheet, lampPicture].map(async (src) => {
      const picture = new Image();
      picture.src = src;
      await picture.decode();
      return picture;
    })
  );

  const tint = document.createElement("canvas").getContext("2d");

  /** Adds the light of the lamp in one colour, or in a gradient. */
  function shine(
    pen: CanvasRenderingContext2D,
    side: number,
    colour: string | CanvasGradient,
    strength: number
  ) {
    if (!tint || strength < 0.004) {
      return;
    }
    tint.canvas.width = side;
    tint.canvas.height = side;
    tint.drawImage(lamp, 0, 0, side, side);
    tint.globalCompositeOperation = "source-in";
    tint.fillStyle = colour;
    tint.fillRect(0, 0, side, side);
    if (typeof colour !== "string") {
      // its front would cut across the nose as a hard edge, so there it lights only the rim
      const middle = side / 2;
      const edge = tint.createRadialGradient(
        middle,
        middle,
        side * 0.2,
        middle,
        middle,
        side * 0.35
      );
      edge.addColorStop(0, "transparent");
      edge.addColorStop(1, "black");
      tint.globalCompositeOperation = "destination-in";
      tint.fillStyle = edge;
      tint.fillRect(0, 0, side, side);
    }
    pen.globalAlpha = Math.min(strength, 1);
    pen.drawImage(tint.canvas, 0, 0);
  }

  return (canvas: HTMLCanvasElement, motion: Motion, side: number) => {
    // half floats: with 8 bits, every faint layer rounds up and the blades turn grey as they spin
    const pen = canvas.getContext("2d", {
      colorType: "float16",
    } as CanvasRenderingContext2DSettings);
    if (!pen) {
      return;
    }
    if (canvas.width !== side) {
      canvas.width = side;
      canvas.height = side;
    }
    const layer = (sheet: HTMLImageElement, angle: number, alpha: number) => {
      const row = Math.min(Math.max(motion.open, 0), 1) * (SHEET.rows - 1);
      const below = Math.floor(row);
      const between = row - below;
      const adds = pen.globalCompositeOperation === "lighter";
      // the pictures go the other way round
      const part = (((-angle / STEP) % 1) + 1) % 1;
      const step = Math.round(part * SHEET.cols);
      const col = step % SHEET.cols;
      // the little that the nearest picture is off by
      pen.save();
      pen.translate(side / 2, side / 2);
      pen.rotate(-((part - step / SHEET.cols) * STEP));
      for (const [r, share] of [
        [below, adds ? 1 - between : 1],
        [below + 1, between],
      ]) {
        if (r < SHEET.rows && share > 0) {
          pen.globalAlpha = alpha * share;
          pen.drawImage(
            sheet,
            col * SHEET.cell,
            r * SHEET.cell,
            SHEET.cell,
            SHEET.cell,
            -side / 2,
            -side / 2,
            side,
            side
          );
        }
      }
      pen.restore();
    };

    const fan = new Path2D();
    fan.arc(side / 2, side / 2, side * INSIDE, 0, TURN);
    const around = new Path2D(fan);
    around.rect(0, 0, side, side);
    const angles = motion.smear();

    pen.globalCompositeOperation = "source-over";
    pen.clearRect(0, 0, side, side);
    pen.globalCompositeOperation = "lighter";
    pen.save();
    pen.clip(around, "evenodd");
    layer(metal, 0, 1);
    layer(fire, 0, motion.fire);
    pen.restore();
    pen.save();
    pen.clip(fan);
    for (const angle of angles) {
      layer(metal, angle, 1 / angles.length);
    }
    for (const angle of angles) {
      layer(fire, angle, motion.fire / angles.length);
    }
    pen.restore();
    shine(pen, side, motion.red ? RED : ORANGE, motion.rim);
    const tail = runner(pen, motion, side);
    shine(pen, side, tail, motion.run);
    shine(pen, side, tail, motion.run * 0.6);
  };
}

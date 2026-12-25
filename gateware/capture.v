// The acquisition of third.v: the divider, the states, the counts before and after the trigger, the
// comparator, and the ring of samples. What it does as Hantek's design is under "The acquisition in the
// configuration" in docs/fpga.md.
//
// All of it is on CLKOS, 125 MHz or slower as `c8 07` has it, which has nothing to do with the clock of
// the registers. Four things cross:
//   - A register: `number` and `word` stand still from its last byte on, `sent` changes a clock later and
//     goes through a synchronizer, and the whole register is taken then, 6 clocks of CLKOS after `sent`
//     at the latest. The first byte of the next write comes three bytes of the SPI after it, 1.3 us: so
//     spi.v takes no divider of CLKOS above 64, 128 ns. The logic between `word` and a register here has
//     3 clocks of CLKOS and one of `rclk` for it, 40 ns or more, and needs no steps in between.
//   - What the registers read: `told` is taken in one clock when `ask` changes and stands still until it
//     changes again, and `ready` changes with it. `heard` in it is the count of the starts.
//   - `expired`, a level, through a synchronizer.
//   - The samples, through the block RAM: it is read when the capture is complete, or where it does not
//     write.
//
// A pair is two bytes of the ring, which has 3072 of them. With both channels on, or with the interleaved
// sampling, a sample that is taken is a pair; with one channel alone it is a byte, the even one first.
module capture(input clk,
  input sent, input [4:0] number, input [31:0] word,
  input expired,                   // the wait of an auto sweep is over
  input [7:0] adc1, input [7:0] adc2,
  input pattern,                   // in place of the ADC; stands still during a capture
  output reg on1, output reg on2,  // the halves of the ADC that are clocked
  input ask, output reg ready,
  output reg [1:0] heard_told, output reg [2:0] state_told, output reg triggered_told,
  output reg round_told, output reg [11:0] end_told, output reg [12:0] edge_told,
  input rclk, input [12:0] address, output [7:0] sample);
  initial begin
    on1 = 1; on2 = 0; ready = 0; heard_told = 0; state_told = 4; triggered_told = 0; round_told = 0;
    end_told = 0; edge_told = 0;
  end

  // A count of samples as the counter below takes it, less one more: bit 18, there is nothing to count; bit
  // 17, the high byte is 0; the high byte; and the low byte less one with a sign.
  function [18:0] split(input [16:0] v);
    split = {v[16], v[15:8] == 8'd0, v[15:8], {1'b0, v[7:0]} - 9'd1};
  endfunction

  // The registers.
  reg [2:0] sync = 0;
  reg came = 0;
  // Which register it is, from `number` that stands still: a clock before it is asked.
  reg is02 = 0, is03 = 0, is06 = 0, is08 = 0, is0e = 0, is0f = 0, is17 = 0;
  reg start = 0, take02 = 0, take03 = 0, take06 = 0, take08 = 0, take0e = 0, take0f = 0;
  reg force = 0, source = 1;       // 02: capture without a trigger; the trigger is on channel 1
  reg rising = 1, falling = 0;     // the edges that trigger
  reg [7:0] lowest = 8'd118, level = 8'd128, highest = 8'd138;  // 03
  reg [18:0] pre = split(17'd1535), post = split(17'd1534);     // 1536 each, less one and less two
  reg interleaved = 0, single = 1; // 0e: both halves of the ADC take one channel; a sample is a byte
  reg even2 = 0, odd2 = 0;         // the byte at the even and at the odd address is of the half 2
  // 0f: its low byte less one with a sign, the rest, and whether that is 0.
  reg [8:0] low = ~9'd0; reg [23:0] high = 0; reg flat = 1;
  wire [8:0] low_word = {1'b0, word[7:0]} - 9'd1;
  reg auto = 0;
  reg [7:0] differs = 0; reg other = 0;  // `word` is not the divider, a few bits at a time
  reg anew = 0;                    // the divider begins anew
  always @(posedge clk) begin
    sync <= {sync[1:0], sent};
    came <= sync[2] ^ sync[1];
    is02 <= number == 5'h02; is03 <= number == 5'h03; is06 <= number == 5'h06; is08 <= number == 5'h08;
    is0e <= number == 5'h0e; is0f <= number == 5'h0f; is17 <= number == 5'h17;
    start  <= came && is17;
    take02 <= came && is02;
    take03 <= came && is03;
    take06 <= came && is06;
    take08 <= came && is08;
    take0e <= came && is0e;
    take0f <= came && is0f;
    differs <= {word[31:28] != high[23:20], word[27:24] != high[19:16], word[23:20] != high[15:12],
      word[19:16] != high[11:8], word[15:12] != high[7:4], word[11:8] != high[3:0],
      low_word[8:4] != low[8:4], low_word[3:0] != low[3:0]};
    other <= differs != 0;
    anew <= came && (is17 || (is0f && other));
    if (start) auto <= word[0];
    // As Hantek's: with bit 1 no edge triggers, and bits 3 and 4 together are the rising one.
    if (take02) begin
      source <= word[0]; force <= word[2];
      rising <= !word[1] && (!word[3] || word[4]); falling <= !word[1] && (word[3] ^ word[4]);
    end
    if (take03) begin lowest <= word[7:0]; level <= word[15:8]; highest <= word[23:16]; end
    if (take06) pre <= split({1'b0, word[15:0]} - 17'd1);
    if (take08) post <= split({1'b0, word[15:0]} - 17'd2);
    if (take0e) begin
      interleaved <= word[0]; single <= !word[0] && !(word[2] && word[3]);
      on1 <= word[0] || word[2]; on2 <= word[0] || word[3];
      // The pair is the channels 1 and 2, or with the interleaved sampling the halves 2 and 1.
      even2 <= word[0] || !word[2]; odd2 <= !word[0] && (!word[2] || word[3]);
    end
    if (take0f) begin low <= low_word; high <= word[31:8]; flat <= word[31:8] == 0; end
  end

  // The divider: a sample every `divider` plus one clocks. The low byte counts down to -1 and takes the new
  // value in the clock in which it is there, so 0 is a sample every clock. It goes round 256 clocks more
  // for each of the rest, `rounds`: in 8 ns 32 bits are too many for one carry chain. A start and another
  // divider begin it anew; the same one written again does not.
  reg [8:0] count = ~9'd0; reg last = 1;
  wire due = count[8] && last;
  reg tick = 0;                    // a clock later: a sample is taken
  // After each turn but the last there are 256 clocks to count `rounds` down: it goes round by a bit in 24 of
  // them, the lowest first, and comes back less one. `last` is told then, whether nothing is left. That needs
  // neither a carry chain nor a second copy of the 24 bits.
  reg [23:0] rounds = 0; reg turning = 0, shift = 0, borrow = 0, left = 0, ended = 0;
  wire window = turning && count[7:5] == 3'd7 && count[4:3] != 2'd3;  // 247 to 224
  wire less = rounds[0] ^ borrow;
  always @(posedge clk) begin
    if (anew) count <= ~9'd0;
    else if (count[8]) count <= last ? low : 9'd254;
    else count <= count - 9'd1;
    tick <= due && !anew;          // none of the time before a start
    if (anew) turning <= 0; else if (count[8]) turning <= !last;
    shift <= window;
    ended <= shift && !window && !count[8];
    if (due) rounds <= high; else if (shift) rounds <= {less, rounds[23:1]};
    if (count[8]) begin borrow <= 1; left <= 0; end
    else if (shift) begin borrow <= borrow && !rounds[0]; left <= left || less; end
    if (anew) last <= 1;
    else if (due) last <= flat;
    else if (ended) last <= !left;
  end

  // The codes, and the comparator, which looks at every one of them, whatever the divider leaves. It is up
  // or down, with a memory:
  //   - Down, it goes up at the highest threshold or above, or at the level or above if the code was below
  //     the lowest one since it went down.
  //   - Up, it goes down below the lowest threshold, or below the level if the code was at the highest one
  //     or above since it went up.
  // It goes on in every state. In the clock after `event` a sample is that of the same code: `late` is
  // the codes 3 clocks later.
  reg [7:0] code1 = 0, code2 = 0, looked = 0;
  // The RAM of LUTs holds them for that time: 48 flip-flops alone, one after another, left nextpnr no place
  // for others.
  (* ram_style = "distributed", no_rw_check *) reg [15:0] held [0:3];
  reg [1:0] place = 0; reg [15:0] late;
  always @(posedge clk) begin
    place <= place + 2'd1;
    held[place] <= {code2, code1};
    late <= held[place ^ 2'd2];
  end
  reg above = 0, passed = 0, below = 0;  // at `highest` or above, at `level` or above, below `lowest`
  reg up = 0, armed = 0;
  wire goes_up = above || (passed && armed), goes_down = below || (!passed && armed);
  wire event = up ? falling && goes_down : rising && goes_up;
  wire up_next = up ? !goes_down : goes_up;
  always @(posedge clk) begin
    code1 <= adc1; code2 <= adc2;
    looked <= source ? code1 : code2;
    above <= looked >= highest; passed <= looked >= level; below <= looked < lowest;
    up <= up_next;
    armed <= (up_next ? above : below) || (armed && up_next == up);
  end

  // The states, one flip-flop each: 0 the roll, 1 the samples before the trigger, 2 waits for it, 3 the
  // samples after it. With none of them the capture is complete, 4.
  reg roll = 0, before = 0, waits = 0, after = 0;
  reg open = 0;                    // one of the first three: every sample is written
  // The samples that are left, less one, in two bytes as the divider: `low_left`, less one again, is below
  // zero when the low byte is 0. With the high byte 0 too, which `short` tells, the next sample is the last.
  reg none = 1, short = 1; reg [7:0] high_left = 0, fewer_left = 0;
  reg [8:0] low_left = 0; reg turned = 0;
  reg load = 0; reg [18:0] from = split(17'd1534);
  reg half = 0;                    // the next sample is the odd byte of its pair, with one channel
  // With one channel the last pair is made whole: one sample more if it has to be.
  wire more = after && (!none || half);
  wire write = tick && (open || more);

  // Something to trigger on, kept until the next sample, which is then the first of those after it; and
  // whether it is an edge.
  reg [1:0] over = 0;
  reg fire = 0, edged = 0;
  wire trigger = tick && waits && fire;
  always @(posedge clk) begin
    over <= {over[0], expired};
    fire <= waits && (event || force || (over[1] && auto) || (fire && !tick));
    edged <= waits && (event || (edged && !tick));
  end

  // While it waits, `post` is loaded again and again: it is less two and not less one, as the sample of the
  // trigger is the first of those after it.
  always @(posedge clk) begin
    if (start) begin
      roll <= word[1]; before <= !word[1]; waits <= 0; after <= 0; open <= 1;
    end else begin
      if (before && none) begin before <= 0; waits <= 1; end
      if (trigger) begin waits <= 0; after <= 1; open <= 0; end
      if (after && !more) after <= 0;
    end
    // `load` is start || waits, and `from` what is loaded, both a clock ahead.
    load <= (came && is17) || (!start && ((before && none) || (waits && !trigger)));
    from <= came && is17 ? pre : post;
    turned <= !load && tick && low_left[8];
    fewer_left <= high_left - 8'd1;
    if (load) {none, short, high_left, low_left} <= from;
    else begin
      if (tick) low_left <= low_left[8] ? 9'd254 : low_left - 9'd1;
      if (tick && low_left[8] && short) none <= 1;
      if (turned) begin high_left <= fewer_left; short <= high_left == 8'd1; end
    end
    half <= !start && single && (half ^ tick);
  end

  // A clock later, the place in the ring, in pairs. `edge_at` is that of the trigger, in bytes: with the
  // interleaved sampling the byte of the half that the trigger looks at.
  reg start1 = 0, whole1 = 0, trigger1 = 0, odd1 = 0, edged1 = 0, triggered = 0;
  reg [1:0] lane = 0;              // the bytes that are written: 0 the even one
  reg [15:0] data = 0;
  reg [2:0] state = 4;
  // In two parts of 6 bits, a carry chain each: the pair 3071, the last of the ring, is 47 and 63.
  // The high part changes once in 64 pairs: `next_high`, what comes after it, is there long before.
  reg [5:0] at_low = 0, at_high = 0, next_high = 1; reg full = 0, top = 0, round = 0;
  wire [11:0] at = {at_high, at_low};
  reg [12:0] edge_at = 0;
  reg [1:0] heard = 0;
  always @(posedge clk) begin
    start1 <= start;
    whole1 <= write && (half || !single);
    lane <= {write && (half || !single), write && !(half && single)};
    data <= {odd2 ? late[15:8] : late[7:0], even2 ? late[15:8] : late[7:0]};
    trigger1 <= trigger; edged1 <= edged;
    odd1 <= single ? half : interleaved && source;
    state <= roll ? 3'd0 : before ? 3'd1 : waits ? 3'd2 : after ? 3'd3 : 3'd4;
    top <= at_high == 6'd47;
    next_high <= top ? 6'd0 : at_high + 6'd1;
    if (start1) begin at_low <= 0; at_high <= 0; full <= 0; round <= 0; heard <= heard + 2'd1; end
    else if (whole1) begin
      at_low <= at_low + 6'd1;
      full <= at_low == 6'd62;
      if (full) at_high <= next_high;
      if (full && top) round <= 1;
    end
    if (trigger1) edge_at <= {at, odd1};
    if (start1) triggered <= 0; else if (trigger1) triggered <= edged1;
  end

  // The pattern is by the address a of a byte: a[7:0] ^ a[12:8].
  wire [7:0] mix = {at[6:0], 1'b0} ^ {3'd0, at[11:7]};
  ring ring(.clk(clk), .lane(lane), .at(at),
    .data(pattern ? {mix ^ 8'd1, mix} : data), .rclk(rclk), .address(address), .sample(sample));

  // What the registers read. All of it is as it was in one clock, `state` with the addresses.
  reg [2:0] asked = 0; reg copy = 0;
  always @(posedge clk) begin
    asked <= {asked[1:0], ask};
    copy <= asked[2] ^ asked[1];
    if (copy) begin
      heard_told <= heard;
      state_told <= state;
      triggered_told <= triggered; round_told <= round; end_told <= at; edge_told <= edge_at;
      ready <= ~ready;
    end
  end
endmodule

// The ring, 6 blocks of 1024 bytes: 3 banks of two lanes, the bytes at the even and at the odd addresses.
// It is written in pairs, or one byte of them, and read a byte at a time: `sample` comes 3 clocks after
// `address`.
module ring(input clk, input [1:0] lane, input [11:0] at, input [15:0] data,
  input rclk, input [12:0] address, output reg [7:0] sample);
  initial sample = 0;
  wire [7:0] q [0:5];
  genvar b, l;
  generate for (b = 0; b < 3; b = b + 1) for (l = 0; l < 2; l = l + 1) begin : block
    reg [7:0] mem [0:1023]; reg [7:0] out;
    always @(posedge clk) if (lane[l] && at[11:10] == b) mem[at[9:0]] <= data[8 * l +: 8];
    always @(posedge rclk) out <= mem[address[10:1]];
    assign q[2 * b + l] = out;
  end endgenerate
  reg [7:0] first = 0, second = 0;
  always @(posedge rclk) begin
    first <= address[11] ? (address[0] ? q[3] : q[2]) : (address[0] ? q[1] : q[0]);
    second <= address[0] ? q[5] : q[4];
    sample <= address[12] ? second : first;
  end
endmodule

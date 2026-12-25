// The acquisition of third.v: the divider, the states, the counts before and after the trigger and the
// addresses in the ring. So far without the ADC, the comparator and the ring: only bit 2 of register 02
// and the end of the wait of an auto sweep trigger. What it does as Hantek's design is under "The
// acquisition in the configuration" in docs/fpga.md.
//
// All of it is on CLKOS, 125 MHz or slower as `c8 07` has it, which has nothing to do with the clock of
// the registers. Three things cross:
//   - A register: `number` and `word` stand still from its last byte on, `sent` changes a clock later and
//     goes through a synchronizer, and the whole register is taken then, 6 clocks of CLKOS after `sent`
//     at the latest. The first byte of the next write comes three bytes of the SPI after it, 1.3 us: so
//     spi.v takes no divider of CLKOS above 64, 128 ns.
//   - What the registers read: `told` is taken in one clock when `ask` changes and stands still until it
//     changes again, and `ready` changes with it. `heard` in it is the count of the starts.
//   - `expired`, a level, through a synchronizer.
//
// A pair is two bytes of the ring, which has 3072 of them. With both channels on, or with the interleaved
// sampling, a sample that is taken is a pair; with one channel alone it is a byte, the even one first.
module capture(input clk,
  input sent, input [4:0] number, input [31:0] word,
  input expired,                   // the wait of an auto sweep is over
  output reg on1, output reg on2,  // the halves of the ADC that are clocked
  input ask, output reg ready,
  output reg [1:0] heard_told, output reg [2:0] state_told, output reg triggered_told,
  output reg round_told, output reg [11:0] end_told, output reg [12:0] edge_told);
  initial begin
    on1 = 1; on2 = 0; ready = 0; heard_told = 0; state_told = 4; triggered_told = 0; round_told = 0;
    end_told = 0; edge_told = 0;
  end

  // The registers.
  reg [2:0] sync = 0;
  reg came = 0;
  // Which register it is, from `number` that stands still: a clock before it is asked.
  reg is02 = 0, is06 = 0, is08 = 0, is0e = 0, is0f = 0, is17 = 0;
  reg start = 0, take02 = 0, take06 = 0, take08 = 0, take0e = 0, take0f = 0;
  reg force = 0, source = 1;       // 02: capture without a trigger; the trigger is on channel 1
  // The counts, `pre` less one and `post` less two, as the counter below takes them: bit 18, there is
  // nothing to count; bit 17, the high byte is 0; the high byte; and the low byte less one with a sign.
  localparam [18:0] PRE = {2'b00, 8'd5, 9'd254}, POST = {2'b00, 8'd5, 9'd253};  // 1536 each
  reg [18:0] pre = PRE, post = POST, pre_word = PRE, post_word = POST;
  reg [16:0] less = 0, less2 = 0;
  reg interleaved = 0, single = 1; // 0e: both halves of the ADC take one channel; a sample is a byte
  // The divider: its low byte less one with a sign, the rest, and whether that is 0.
  reg [8:0] low = ~9'd0, less_low = 0; reg [23:0] high = 0; reg flat = 1; reg [5:0] empty = 0;
  reg auto = 0;
  reg [8:0] differs = 0;
  reg other = 0, anew = 0;         // `word` is not the divider; the divider begins anew
  always @(posedge clk) begin
    sync <= {sync[1:0], sent};
    came <= sync[2] ^ sync[1];
    is02 <= number == 5'h02; is06 <= number == 5'h06; is08 <= number == 5'h08;
    is0e <= number == 5'h0e; is0f <= number == 5'h0f; is17 <= number == 5'h17;
    start  <= came && is17;
    take02 <= came && is02;
    take06 <= came && is06;
    take08 <= came && is08;
    take0e <= came && is0e;
    take0f <= came && is0f;
    less <= {1'b0, word[15:0]} - 17'd1;
    less2 <= less - 17'd1;
    pre_word <= {less[16], less[15:8] == 0, less[15:8], {1'b0, less[7:0]} - 9'd1};
    post_word <= {less2[16], less2[15:8] == 0, less2[15:8], {1'b0, less2[7:0]} - 9'd1};
    less_low <= {1'b0, word[7:0]} - 9'd1;
    differs <= {less_low[8] != low[8], less_low[7:4] != low[7:4], less_low[3:0] != low[3:0],
      word[31:28] != high[23:20], word[27:24] != high[19:16], word[23:20] != high[15:12],
      word[19:16] != high[11:8], word[15:12] != high[7:4], word[11:8] != high[3:0]};
    empty <= {word[31:28] == 0, word[27:24] == 0, word[23:20] == 0, word[19:16] == 0, word[15:12] == 0,
      word[11:8] == 0};
    other <= differs != 0;
    anew <= came && (is17 || (is0f && other));
    if (start) auto <= word[0];
    if (take02) begin source <= word[0]; force <= word[2]; end
    if (take06) pre <= pre_word;
    if (take08) post <= post_word;
    if (take0e) begin
      interleaved <= word[0]; single <= !word[0] && !(word[2] && word[3]);
      on1 <= word[0] || word[2]; on2 <= word[0] || word[3];
    end
    if (take0f) begin low <= less_low; high <= word[31:8]; flat <= &empty; end
  end

  // The divider: a sample every `divider` plus one clocks. The low byte counts down to -1 and takes the new
  // value in the clock in which it is there, so 0 is a sample every clock. It goes round 256 clocks more
  // for each of the rest, `rounds`: in 8 ns 32 bits are too many for one carry chain. A start and another
  // divider begin it anew; the same one written again does not.
  reg [8:0] count = ~9'd0; reg last = 1;
  wire due = count[8] && last;
  reg tick = 0;                    // a clock later: a sample is taken
  // `rounds` is counted some clocks after the turn, and `last` tells 4 clocks after it whether it is the
  // last one: that is long before the 256 clocks are over.
  reg [23:0] rounds = 0, fewer = 0; reg [5:0] gone = 0; reg [3:0] turn = 0;
  always @(posedge clk) begin
    if (anew) count <= ~9'd0;
    else if (count[8]) count <= last ? low : 9'd254;
    else count <= count - 9'd1;
    tick <= due && !anew;          // none of the time before a start
    turn <= anew || due ? 4'd0 : {turn[2:0], count[8]};
    fewer <= rounds - 24'd1;
    if (due) rounds <= high;
    else if (turn[0]) rounds <= fewer;
    gone <= {rounds[23:20] == 0, rounds[19:16] == 0, rounds[15:12] == 0, rounds[11:8] == 0,
      rounds[7:4] == 0, rounds[3:0] == 0};
    if (anew) last <= 1;
    else if (due) last <= flat;
    else if (turn[3]) last <= &gone;
  end

  // The states, one flip-flop each: 0 the roll, 1 the samples before the trigger, 2 waits for it, 3 the
  // samples after it. With none of them the capture is complete, 4.
  reg roll = 0, before = 0, waits = 0, after = 0;
  reg open = 0;                    // one of the first three: every sample is written
  // The samples that are left, less one, in two bytes as the divider: `low_left`, less one again, is below
  // zero when the low byte is 0. With the high byte 0 too, which `short` tells, the next sample is the last.
  reg none = 1, short = 1; reg [7:0] high_left = 0, fewer_left = 0;
  reg [8:0] low_left = 0; reg turned = 0;
  reg load = 0; reg [18:0] from = POST;
  reg half = 0;                    // the next sample is the odd byte of its pair, with one channel
  // With one channel the last pair is made whole: one sample more if it has to be.
  wire more = after && (!none || half);
  wire write = tick && (open || more);

  // Something to trigger on, kept until the next sample, which is then the first of those after it.
  reg [1:0] over = 0;
  reg fire = 0;
  wire trigger = tick && waits && fire;
  always @(posedge clk) begin
    over <= {over[0], expired};
    fire <= waits && (force || (over[1] && auto) || (fire && !tick));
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
  reg start1 = 0, whole1 = 0, trigger1 = 0, odd1 = 0;
  reg [2:0] state = 4;
  // In two parts of 6 bits, a carry chain each: the pair 3071, the last of the ring, is 47 and 63.
  reg [5:0] at_low = 0, at_high = 0; reg full = 0, top = 0, round = 0;
  wire [11:0] at = {at_high, at_low};
  reg [12:0] edge_at = 0;
  reg [1:0] heard = 0;
  always @(posedge clk) begin
    start1 <= start;
    whole1 <= write && (half || !single);
    trigger1 <= trigger;
    odd1 <= single ? half : interleaved && source;
    state <= roll ? 3'd0 : before ? 3'd1 : waits ? 3'd2 : after ? 3'd3 : 3'd4;
    top <= at_high == 6'd47;
    if (start1) begin at_low <= 0; at_high <= 0; full <= 0; round <= 0; heard <= heard + 2'd1; end
    else if (whole1) begin
      at_low <= at_low + 6'd1;
      full <= at_low == 6'd62;
      if (full) at_high <= top ? 6'd0 : at_high + 6'd1;
      if (full && top) round <= 1;
    end
    if (trigger1) edge_at <= {at, odd1};
  end

  // What the registers read. All of it is as it was in one clock, `state` with the addresses.
  reg [2:0] asked = 0; reg copy = 0;
  always @(posedge clk) begin
    asked <= {asked[1:0], ask};
    copy <= asked[2] ^ asked[1];
    if (copy) begin
      heard_told <= heard;
      state_told <= state;
      triggered_told <= 0; round_told <= round; end_told <= at; edge_told <= edge_at;
      ready <= ~ready;
    end
  end
endmodule

// The third gateware for a scope, which is to become the acquisition that the firmware works with in
// place of Hantek's design. So far it has the clock of the capture with its divider and, in capture.v,
// the states, the counts and the addresses of a capture, but no samples and no trigger on an edge. It is
// quiet otherwise: the input stages at GND, the offsets near the middle, as first.v, see there.
//
// Registers that are written, as Hantek's unless it says so. One is taken whole with its last byte, and
// not at all if there are fewer:
//   02  1 byte. Bit 0: the trigger is on channel 1. Bit 2: capture without a trigger
//   06  2 bytes, the samples before the trigger; 08, 2 bytes, those after it
//   0e  1 byte. Bit 0: both halves of the ADC take one channel. Bits 2 and 3: channel 1 and 2 are on.
//       The clock of a half that none of them asks for stands still
//   0f  4 bytes, the divider of the samples less one: all 32 bits count
//   13  not one of Hantek's. 2 bytes, the wait of an auto sweep for its trigger, in periods of 1.05 ms,
//       65536 clocks of 62.5 MHz. 100 at first
//   17  1 byte, starts a capture. Bit 0: an auto sweep. Bit 1: the roll
//   c8 07  the divider of CLKOS less one, 3 to 63: CLKOS is 500 MHz divided by it
// Registers that are read:
//   00  status, as Hantek's; not complete from the write of register 17 on. Bit 0, a trigger, is 0 so far
//   01  2 bytes, the address of the trigger in pairs; 03, 2 bytes, the address after the last sample
//   05  the version, 47 57 03 00 00 00 f3 00
//   13  not one of Hantek's. 2 bytes, the address of the sample of the trigger in bytes: register 01
//       times two, and one more if it is the odd byte of the pair
// Another register reads 0, and a write of it does nothing. The bytes of one read are of one moment.
module top(input clk25, input cs,
  output reg stage1_sel, output reg stage1_clk, output reg stage1_data,
  output reg stage2_sel, output reg stage2_clk, output reg stage2_data,
  output reg offset1, output reg offset2,
  output adc1_clk, output adc2_clk, output join1, output join2, output sync);
  // clk250 and clk have nothing to do with the divider. `sampling`, CLKOS, is 125 MHz until it is
  // written: nextpnr checks it for that, and it is never faster. Take whatever goes between it and the
  // other two as going between clocks that have nothing to do with each other.
  wire clk250, sampling, clk;
  EHXPLLJ #(.CLKI_DIV(1), .CLKFB_DIV(10), .CLKOP_DIV(2), .CLKOS_DIV(4), .CLKOS2_DIV(8),
    .CLKOP_CPHASE(1), .CLKOS_CPHASE(3), .CLKOS2_CPHASE(7), .FEEDBK_PATH("CLKOP"), .PLL_USE_WB("ENABLED"))
    pll(.CLKI(clk25), .CLKFB(clk250), .CLKOP(clk250), .CLKOS(sampling), .CLKOS2(clk),
    .RST(1'b0), .STDBY(1'b0), .PHASESEL0(1'b0), .PHASESEL1(1'b0), .PHASEDIR(1'b0), .PHASESTEP(1'b0), .LOADREG(1'b0),
    .PLLWAKESYNC(1'b0), .RESETM(1'b0), .RESETC(1'b0), .RESETD(1'b0), .ENCLKOP(1'b1), .ENCLKOS(1'b1), .ENCLKOS2(1'b1), .ENCLKOS3(1'b0));

  assign join1 = 1'b0, join2 = 1'b0, sync = 1'b0;
  // The clocks of the ADC, half a period apart as Hantek's, each low while its half is not used. A LUT
  // each: nextpnr has no way from a global net to a pad, and does not know the registers of the pads.
  wire on1, on2;
  assign adc1_clk = sampling && on1, adc2_clk = !sampling && on2;

  // As in first.v, see there: the offsets, and the byte f0 to both input stages every 131 us.
  reg [12:0] t = 0;
  always @(posedge clk) t <= t + 1;
  always @(posedge clk) begin offset1 <= t[12]; offset2 <= t[12]; end
  localparam [7:0] SAFE = 8'hf0;
  reg bits = 0, rest = 0, sel = 1, sck = 0, sda = 0;
  reg [5:0] tick = 0;
  always @(posedge clk) begin
    tick <= t[5:0];
    bits <= t[12:6] == 7'd2;
    rest <= t[12:2] == 11'd48;
    sel <= !(bits || rest);
    sck <= bits && tick[2];
    sda <= bits && SAFE[~tick[5:3]];
  end
  initial begin
    stage1_sel = 1; stage1_clk = 0; stage1_data = 0; stage2_sel = 1; stage2_clk = 0; stage2_data = 0;
    offset1 = 0; offset2 = 0;
  end
  always @(posedge clk) begin
    stage1_sel <= sel; stage1_clk <= sck; stage1_data <= sda;
    stage2_sel <= sel; stage2_clk <= sck; stage2_data <= sda;
  end

  // A register that is written: its bytes come into `word`, one after another, and with the last one
  // `sent` changes, a clock after both stand still. The same `word` is for all of them.
  wire [3:0] n; wire [7:0] rx, register; wire [6:0] at; wire put, idle;
  reg [31:0] word = 0; reg [4:0] number = 0; reg last = 0, sent = 0;
  reg [1:0] size;                  // the place of the last byte
  always @*
    case (at[6:2])
      5'h02, 5'h0e, 5'h17: size = 0;
      5'h06, 5'h08, 5'h13: size = 1;
      default: size = 3;
    endcase
  always @(posedge clk) begin
    if (put) number <= at[6:2];
    if (put && at[1:0] == 0) word[7:0] <= rx;
    if (put && at[1:0] == 1) word[15:8] <= rx;
    if (put && at[1:0] == 2) word[23:16] <= rx;
    if (put && at[1:0] == 3) word[31:24] <= rx;
    last <= put && at[1:0] == size;
    if (last) sent <= ~sent;
  end

  // What is on this clock itself: the start, for the status, and the wait of an auto sweep.
  reg [1:0] starts = 0; reg auto = 0, roll = 0; reg [15:0] patience = 16'd100;
  always @(posedge clk) begin
    if (last && number == 5'h17) begin starts <= starts + 2'd1; auto <= word[0]; roll <= word[1]; end
    if (last && number == 5'h13) patience <= word[15:0];
  end

  wire ready, triggered_told, round_told; wire [1:0] heard_told; wire [2:0] state_told;
  wire [11:0] end_told; wire [12:0] edge_told;
  reg ask = 0, expired = 0;
  capture capture(.clk(sampling), .sent(sent), .number(number), .word(word), .expired(expired),
    .on1(on1), .on2(on2), .ask(ask), .ready(ready), .heard_told(heard_told),
    .state_told(state_told), .triggered_told(triggered_told), .round_told(round_told), .end_told(end_told), .edge_told(edge_told));

  // What the capture tells, copied again and again, but not while a frame reads it: from its byte 2 on,
  // the first that is answered, it stands still.
  reg [2:0] readied = 0;
  reg [1:0] heard = 0; reg [2:0] state = 4; reg triggered = 0, round = 0;
  reg [11:0] stop = 0; reg [12:0] edge_at = 0;
  // Not a clock later: the low byte of an answer would be of one copy and the high byte of the next.
  wire still = !idle && n[3:1] != 0;
  always @(posedge clk) begin
    readied <= {readied[1:0], ready};
    // `ask` is `ready` of the last copy turned over.
    if (readied[2] == ask && !still) begin
      heard <= heard_told; state <= state_told; triggered <= triggered_told; round <= round_told;
      stop <= end_told; edge_at <= edge_told;
      ask <= ~ask;
    end
  end
  // The capture has not heard the last start yet: what it tells is of the one before.
  wire starting = heard != starts;

  // The wait of an auto sweep, from the state 2 on.
  reg [15:0] beat = 0; reg beats = 0; reg [16:0] wait_left = 0;
  reg waits = 0;
  always @(posedge clk) begin
    beat <= beat + 1;
    beats <= &beat;
    waits <= auto && state == 2 && !starting;
    // Down with `sent` and not after it: a capture without samples before the trigger waits for it some
    // clocks later, and is not to see that the wait of the last one was over.
    if (!waits || starting || (last && number == 5'h17)) begin
      wait_left <= {1'b0, patience}; expired <= 0;
    end
    else if (wait_left[16]) expired <= 1;
    else if (beats) wait_left <= wait_left - 17'd1;
  end

  reg [7:0] status = 0;
  always @(posedge clk)
    status <= starting ? {5'd0, !roll, 2'd0} : {2'd0, round, state, state == 4, triggered};
  wire [11:0] stopped = starting ? 12'd0 : stop;
  reg [7:0] answer = 0;
  always @(posedge clk)
    case ({register, n})
      {8'h01, 4'd2}: answer <= edge_at[8:1];
      {8'h01, 4'd3}: answer <= {4'd0, edge_at[12:9]};
      {8'h03, 4'd2}: answer <= stopped[7:0];
      {8'h03, 4'd3}: answer <= {4'd0, stopped[11:8]};
      {8'h13, 4'd2}: answer <= edge_at[7:0];
      {8'h13, 4'd3}: answer <= {3'd0, edge_at[12:8]};
      {8'h05, 4'd2}: answer <= 8'h47;
      {8'h05, 4'd3}: answer <= 8'h57;
      {8'h05, 4'd4}: answer <= 8'h03;
      {8'h05, 4'd8}: answer <= 8'hf3;
      default: answer <= register == 0 ? status : 8'h00;
    endcase
  spi_registers #(.DIVIDER(1)) spi(.clk(clk), .cs(cs), .n(n), .rx(rx), .register(register), .at(at), .put(put),
    .idle(idle), .answer(answer));
endmodule

// The second gateware for a scope: a capture of channel 1 without a trigger, to find out on a device
// whether the clock of the ADC, the moment its data is taken, the memory and the read of the samples
// are right. The inputs are at GND, or by register 16 at DC and 500 mV/div, where the offset moves
// the trace.
//
// What the pads have to be is from Hantek's design, "The pins of the FPGA" in docs/fpga.md. The input
// stages, the pads that are held and those that are not driven are as in first.v, see there.
//
// Registers, as Hantek's unless it says so:
//   00  status: 0c while the samples are taken, 32 when the ring is full
//   03  the address after the last sample, in pairs of bytes: 0 when the ring is full
//   05  the version, 47 57 02 01 00 00 f2 00; the one before it had 00 in place of 01 and no bit 2 in
//       register 16
//   0a  the offset of channel 1, 0c that of channel 2: 16 bits, of which the lowest does nothing
//   16  not one of Hantek's. Bit 0: the clock of the ADC is inverted, so that its data is taken half a
//       period, 4 ns, earlier or later. Bit 1: a pattern in place of the ADC, for the byte at address a
//       of the ring a[7:0] ^ a[12:8]. Bit 2: both input stages at DC and 500 mV/div, 90, and not at GND,
//       f0, where the ADC is off the amplifier that the offset goes to
//   17  a write starts a capture of 6144 samples at 125 MS/s, from address 0 on
// Another register reads 0, and a write of it does nothing.
module top(input clk25, input cs, input [7:0] adc,
  output reg stage1_sel, output reg stage1_clk, output reg stage1_data,
  output reg stage2_sel, output reg stage2_clk, output reg stage2_data,
  output offset1, output offset2,
  output adc1_clk, output adc2_clk, output join1, output join2, output sync);
  wire clk250, clk125, clk;
  EHXPLLJ #(.CLKI_DIV(1), .CLKFB_DIV(10), .CLKOP_DIV(2), .CLKOS_DIV(4), .CLKOS2_DIV(8),
    .CLKOP_CPHASE(1), .CLKOS_CPHASE(3), .CLKOS2_CPHASE(7), .FEEDBK_PATH("CLKOP"))
    pll(.CLKI(clk25), .CLKFB(clk250), .CLKOP(clk250), .CLKOS(clk125), .CLKOS2(clk),
    .RST(1'b0), .STDBY(1'b0), .PHASESEL0(1'b0), .PHASESEL1(1'b0), .PHASEDIR(1'b0), .PHASESTEP(1'b0), .LOADREG(1'b0),
    .PLLWAKESYNC(1'b0), .RESETM(1'b0), .RESETC(1'b0), .RESETD(1'b0), .ENCLKOP(1'b1), .ENCLKOS(1'b1), .ENCLKOS2(1'b1), .ENCLKOS3(1'b0));

  assign adc2_clk = 1'b0, join1 = 1'b0, join2 = 1'b0, sync = 1'b0;

  // The input stages: one of two bytes, again and again. As in first.v, but for the choice. The bits 0
  // and 3, the coils of the relay, are 0 in both, so that no mix of them has a coil: the relay stays
  // where the firmware left it.
  reg [12:0] t = 0;
  always @(posedge clk) t <= t + 1;
  localparam [7:0] GND = 8'hf0, DC = 8'h90;
  reg amplifier = 0, live = 0;     // bit 2 of register 16, and as it was when the frame began
  always @(posedge clk) if (t == 0) live <= amplifier;
  reg bits = 0, rest = 0, sel = 1, sck = 0, sda = 0;
  reg [5:0] tick = 0;
  always @(posedge clk) begin
    tick <= t[5:0];
    bits <= t[12:6] == 7'd2;
    rest <= t[12:2] == 11'd48;
    sel <= !(bits || rest);
    sck <= bits && tick[2];
    sda <= bits && (live ? DC[~tick[5:3]] : GND[~tick[5:3]]);
  end
  initial begin
    stage1_sel = 1; stage1_clk = 0; stage1_data = 0; stage2_sel = 1; stage2_clk = 0; stage2_data = 0;
  end
  always @(posedge clk) begin
    stage1_sel <= sel; stage1_clk <= sck; stage1_data <= sda;
    stage2_sel <= sel; stage2_clk <= sck; stage2_data <= sda;
  end

  // The registers that are written, at 62.5 MHz.
  wire [3:0] n; wire [7:0] rx, register; wire [6:0] at; wire put, fetch, taken;
  reg [15:0] low1 = 16'h7fff, low2 = 16'h7fff;
  reg invert = 0, pattern = 0;
  reg start = 0;                   // changes with each start
  reg last1 = 0, last2 = 0, new1 = 0, new2 = 0;
  always @(posedge clk) begin
    if (put && at == {5'h0a, 2'd0}) low1[7:0] <= rx;
    if (put && at == {5'h0a, 2'd1}) low1[15:8] <= rx;
    if (put && at == {5'h0c, 2'd0}) low2[7:0] <= rx;
    if (put && at == {5'h0c, 2'd1}) low2[15:8] <= rx;
    if (put && at == {5'h16, 2'd0}) begin invert <= rx[0]; pattern <= rx[1]; amplifier <= rx[2]; end
    if (put && at == {5'h17, 2'd0}) start <= ~start;
    // A clock after the last byte, when the number stands still.
    last1 <= put && at == {5'h0a, 2'd1}; new1 <= new1 ^ last1;
    last2 <= put && at == {5'h0c, 2'd1}; new2 <= new2 ^ last2;
  end

  // The offsets: a period of 32768 clocks of 125 MHz, 3815 Hz, low for the value plus one of 65536.
  reg [14:0] phase = 0; reg turn = 0;
  always @(posedge clk125) begin phase <= phase + 1; turn <= phase == 15'h7ffe; end
  offset one(.clk(clk125), .phase(phase), .turn(turn), .low(low1[15:1]), .sent(new1), .out(offset1));
  offset two(.clk(clk125), .phase(phase), .turn(turn), .low(low2[15:1]), .sent(new2), .out(offset2));

  // The clock of the ADC. One LUT, and `invert` stands still while a capture is taken.
  assign adc1_clk = clk125 ^ invert;

  // The capture, at 125 MHz. The address is a place in a block of 1024 and one bit for each block.
  reg [3:0] started = 0; reg [1:0] patterned = 0;
  reg [9:0] a = 0, a1 = 0; reg [5:0] block = 6'd1, block1 = 0;
  reg taking = 1, top = 0;
  reg [7:0] code = 0, made = 0, data = 0;
  wire [2:0] which = {block[4] | block[5], block[2] | block[3], block[1] | block[3] | block[5]};
  always @(posedge clk125) begin
    started <= {started[2:0], start};
    patterned <= {patterned[0], pattern};
    code <= adc;
    // One stage: the address, and with it the byte.
    top <= a == 10'd1022 && taking;
    if (started[3] != started[2]) begin a <= 0; block <= 6'd1; taking <= 1; top <= 0; end
    else if (taking) begin
      a <= a + 1;
      if (top) begin block <= {block[4:0], 1'b0}; if (block[5]) taking <= 0; end
    end
    made <= a[7:0] ^ {3'd0, which, a[9:8]};
    a1 <= a; block1 <= taking ? block : 6'd0;
  end
  // Another, for the choice.
  reg [9:0] a2 = 0; reg [5:0] block2 = 0; reg [7:0] code1 = 0;
  always @(posedge clk125) begin
    a2 <= a1; block2 <= block1; code1 <= code;
    data <= patterned[1] ? made : code1;
  end

  // The ring, read at 62.5 MHz.
  reg [12:0] address = 0;
  wire [7:0] q [0:5];
  genvar k;
  generate for (k = 0; k < 6; k = k + 1) begin : ring
    reg [7:0] mem [0:1023]; reg [7:0] out;
    always @(posedge clk125) if (block2[k]) mem[a2] <= data;
    always @(posedge clk) out <= mem[address[9:0]];
    assign q[k] = out;
  end endgenerate
  reg [7:0] low_blocks = 0, high_blocks = 0, sample = 0;
  always @(posedge clk) begin
    low_blocks <= address[11] ? (address[10] ? q[3] : q[2]) : (address[10] ? q[1] : q[0]);
    high_blocks <= address[10] ? q[5] : q[4];
    sample <= address[12] ? high_blocks : low_blocks;
  end
  // The address comes with bytes 2 and 3; byte 8 is the first sample and is taken after byte 6.
  reg seventh = 0;                 // this byte is number 6 or a later one
  reg around = 0;
  always @(posedge clk) begin
    seventh <= n >= 7;
    around <= address == 13'd6143;
    if (taken && fetch && n == 3) address[7:0] <= rx;
    else if (taken && fetch && n == 4) address[12:8] <= rx[4:0];
    else if (taken && fetch && seventh) address <= around ? 13'd0 : address + 1;
  end

  // What is read. The address after the last sample is known when `taking` is off, and before it is
  // not told: it is 0 while the samples are taken too.
  reg [1:0] busy = 2'b11;
  always @(posedge clk) busy <= {busy[0], taking};
  reg [7:0] answer = 0;
  always @(posedge clk)
    if (fetch) answer <= sample;
    else case ({register, n})
      {8'h05, 4'd2}: answer <= 8'h47;
      {8'h05, 4'd3}: answer <= 8'h57;
      {8'h05, 4'd4}: answer <= 8'h02;
      {8'h05, 4'd5}: answer <= 8'h01;
      {8'h05, 4'd8}: answer <= 8'hf2;
      default: answer <= register != 0 ? 8'h00 : busy[1] ? 8'h0c : 8'h32;
    endcase
  spi_registers spi(.clk(clk), .cs(cs), .ready(1'b1), .n(n), .rx(rx), .register(register), .at(at), .put(put),
    .fetch(fetch), .taken(taken), .answer(answer));
endmodule

// A pulse train: low from the start of the period for `low` plus one clocks, high for the rest.
module offset(input clk, input [14:0] phase, input turn, input [14:0] low, input sent, output reg out);
  reg [3:0] sync = 0; reg waits = 0; reg [14:0] value = 15'h3fff;
  reg [4:0] same = 0; reg hit = 0; reg [1:0] begins = 0;
  initial out = 0;
  always @(posedge clk) begin
    sync <= {sync[2:0], sent};
    // A new value counts from the start of a period on: no period is made of two.
    waits <= (sync[3] ^ sync[2]) | (waits & ~turn);
    if (turn && waits) value <= low;
    same <= {phase[14:12] == value[14:12], phase[11:9] == value[11:9], phase[8:6] == value[8:6],
      phase[5:3] == value[5:3], phase[2:0] == value[2:0]};
    hit <= &same;
    // Two clocks behind the phase, as `hit`: a value of 0 is low for one clock.
    begins <= {begins[0], turn};
    out <= !begins[1] && (hit || out);
  end
endmodule

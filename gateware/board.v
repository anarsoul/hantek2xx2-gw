// What third.v sends to the board when a register is written: the bytes of the input stages, registers 00
// and 01, the offsets, registers 0a and 0c, and what the generator makes of register 18 and its table.

// The input stages. A frame is as Hantek's, bit 7 first, 128 ns a bit, valid at the rising clock, the clock
// low when the select goes up, and goes to a stage after each write of its register. Clock and data go
// only to the stage that is meant.
//
// Until the first write of its register a stage gets SAFE every 131 us, as from first.v, see there: while the
// FPGA has no design these pads float, and the PLL is not locked at once. After it there is no frame
// without a write but one, so nothing moves on these pads during a capture.
//
// Bits 0 and 3 are the coils of a relay, made for pulses of 50 ms, and it is the firmware that ends a pulse.
// If it does not, because it hangs or its write is lost, this does: 95 to 97 periods of 1.05 ms, 100 to
// 102 ms, after the first write with a coil the stage gets its byte once more without them. A coil written
// again and again does not make it longer, and none is sent until a byte without a coil has been
// written. A byte with both of them, which the firmware never sends, goes out with neither.
module stages(input clk, input [12:0] t, input beats,  // the time, and every 65536 clocks of it
  input [1:0] wrote, input [7:0] word,
  output reg [1:0] sel, output reg [1:0] sck, output reg [1:0] sda);
  initial begin sel = 2'b11; sck = 0; sda = 0; end
  localparam [7:0] SAFE = 8'hf0;       // DC and GND

  reg again = 0; always @(posedge clk) again <= t == 13'd128;

  // A stage whose byte is to be sent, and the one that is sent now.
  reg [1:0] due = 0;
  reg busy = 0, which = 0; reg [6:0] f = 0; reg [7:0] out = 0;
  wire go = !busy && due != 0;
  wire next = !due[0];

  wire [15:0] bytes;
  genvar n;
  generate for (n = 0; n < 2; n = n + 1) begin : stage
    reg [7:0] value = SAFE; reg written = 0;
    reg [6:0] held = 0;                // periods with a coil, up to 96
    wire over = held[6] && held[5];
    reg was_over = 0;
    wire dry = over || (value[0] && value[3]);
    assign bytes[8 * n +: 8] = {value[7:4], value[3] && !dry, value[2:1], value[0] && !dry};
    always @(posedge clk) begin
      if (wrote[n]) begin value <= word; written <= 1; end
      if (!value[0] && !value[3]) held <= 0;
      else if (beats && !over) held <= held + 7'd1;
      was_over <= over;
      // A write while a frame is on its way makes another one.
      if (wrote[n] || (again && !written) || (over && !was_over)) due[n] <= 1;
      else if (go && next == n) due[n] <= 0;
    end
  end endgenerate

  // 8 bits of 8 clocks, 4 clocks until the select goes up, and 4 before the next frame.
  wire low = busy && !(f[6] && (f[3] || f[2]));
  wire bits = busy && !f[6];
  always @(posedge clk) begin
    if (go) begin busy <= 1; which <= next; f <= 0; out <= next ? bytes[15:8] : bytes[7:0]; end
    else if (busy) begin
      f <= f + 7'd1;
      if (f[2:0] == 7) out <= {out[6:0], 1'b0};
      if (f[6] && f[3]) busy <= 0;
    end
    sel <= ~{low && which, low && !which};
    sck <= {bits && which, bits && !which} & {2{f[2]}};
    sda <= {bits && which, bits && !which} & {2{out[7]}};
  end
endmodule

// What goes to 250 MHz: `load` tells for one clock that `word` is a new value of one of the registers, 0a and
// 0c from bit 0 on. `sent` changes when a register has been written, `number` and `word` stand still from
// before that until the next write 1.3 us later, and the value is taken some 30 ns after `sent`.
module arrive(input clk250, input sent, input [4:0] number, output reg [1:0] load);
  initial load = 0;
  reg [2:0] sync = 0; reg [1:0] is = 0; reg came = 0;
  always @(posedge clk250) begin
    sync <= {sync[1:0], sent};
    came <= sync[2] ^ sync[1];
    is <= {number == 5'h0c, number == 5'h0a};
    load <= is & {2{came}};
  end
endmodule

// The offsets, as Hantek's: a pulse train of 250 MHz / 65536, 3815 Hz, for each channel, low for the value
// plus one clocks and high for the rest. In the middle until the first write.
//
// There is one LUT between two flip-flops: the count and the comparison go a bit at a time, the lowest first,
// bit k of them k clocks after bit 0. An output is high while the count is above the value, and not from the
// clock on in which they are equal: so a new value can come at any time, and the period in which it comes is
// low for a time between those of the old and the new one, or as long as one of them. For the 16 clocks after
// it, 64 ns, the bits may be of both.
module offsets(input clk250, input [1:0] load, input [15:0] word, output reg [1:0] pwm);
  initial pwm = 0;
  localparam [15:0] MIDDLE = 16'h7fff;
  wire [16:0] up; assign up[0] = 1'b1;
  genvar k, n;
  generate for (k = 0; k < 16; k = k + 1) begin : count
    reg m = 0, c = 0;
    always @(posedge clk250) begin m <= m ^ up[k]; c <= m & up[k]; end
    assign up[k + 1] = c;
  end endgenerate

  generate for (n = 0; n < 2; n = n + 1) begin : channel
    reg [15:0] value = MIDDLE;
    reg first = 0, second = 0;     // a byte each, for a short way to the flip-flops
    always @(posedge clk250) begin
      first <= load[n]; second <= first;
      if (first) value[7:0] <= word[7:0];
      if (second) value[15:8] <= word[15:8];
    end
    wire [16:0] above; assign above[0] = 1'b0;  // the count is above the value, by the bits below k
    for (k = 0; k < 16; k = k + 1) begin : part
      reg h = 0;
      always @(posedge clk250) h <= value[k] ? count[k].m & above[k] : count[k].m | above[k];
      assign above[k + 1] = h;
    end
    always @(posedge clk250) pwm[n] <= above[16];
  end endgenerate
endmodule

// The generator: a phase, to which the frequency is added every 8 ns, reads a table of 512 words, one period, with
// its top 9 bits. A word has the code of the DAC in bits 15 to 4 and the level of the test signal in bit 0. Until
// the first write of the table all of it is the middle and low.
//
// It runs at 125 MHz and not at 250 MHz as Hantek's: at the speed grade -4 the block RAM is made for a clock that is
// high and low for 3.33 ns each, 150 MHz, which nextpnr does not check. Register 18 counts in 2^32 / 250 MHz as
// Hantek's, so twice of it is added and its bit 31 does nothing.
//
// `word` and `number` stand still as for `arrive` above, and the value is taken some 40 ns after `sent`. The carry
// into the high half comes a clock later, so where the frequency changes the phase is off by 2^-16 of a period at the
// most, once; the same frequency written again changes nothing.
//
// The table is written on the clock of the registers, a word at a time, while it is read: a word that is read just
// then can be of both, and until the last one is written the period is made of the old and the new table.
module generator(input clk, input sent, input [4:0] number, input [30:0] word,
  input wclk, input write, input [8:0] at, input [15:0] value,
  output reg [11:0] dac, output reg sync);
  initial begin dac = 12'h7ff; sync = 0; end
  reg [2:0] heard = 0; reg came = 0, is = 0, load = 0;
  reg [31:1] step = 0, phase = 0; reg carry = 0;
  always @(posedge clk) begin
    heard <= {heard[1:0], sent};
    came <= heard[2] ^ heard[1];
    is <= number == 5'h18;
    load <= is && came;
    if (load) step <= word;
    {carry, phase[15:1]} <= phase[15:1] + step[15:1];
    phase[31:16] <= phase[31:16] + step[31:16] + carry;
  end

  // The block RAM with the register at its output, 1 ns from the clock to the data and not 5.2 ns, which yosys
  // does not make by itself. The flip-flops behind it are for the way to the pads, which is up to 3.5 ns longer for a
  // bit than for another without them. Written 18 bits wide, the 9 low bits
  // of a word come out as the 9 high ones, and the other way round.
  wire [8:0] a = phase[31:23];
  wire [17:0] d = {2'd0, value}, q;
  localparam [319:0] MIDDLE = {16{20'h07ff0}};
  PDPW8KC #(.DATA_WIDTH_W(18), .DATA_WIDTH_R(18), .REGMODE("OUTREG"), .GSR("DISABLED"),
    .INITVAL_00(MIDDLE), .INITVAL_01(MIDDLE), .INITVAL_02(MIDDLE), .INITVAL_03(MIDDLE), .INITVAL_04(MIDDLE), .INITVAL_05(MIDDLE), .INITVAL_06(MIDDLE), .INITVAL_07(MIDDLE),
    .INITVAL_08(MIDDLE), .INITVAL_09(MIDDLE), .INITVAL_0A(MIDDLE), .INITVAL_0B(MIDDLE), .INITVAL_0C(MIDDLE), .INITVAL_0D(MIDDLE), .INITVAL_0E(MIDDLE), .INITVAL_0F(MIDDLE),
    .INITVAL_10(MIDDLE), .INITVAL_11(MIDDLE), .INITVAL_12(MIDDLE), .INITVAL_13(MIDDLE), .INITVAL_14(MIDDLE), .INITVAL_15(MIDDLE), .INITVAL_16(MIDDLE), .INITVAL_17(MIDDLE),
    .INITVAL_18(MIDDLE), .INITVAL_19(MIDDLE), .INITVAL_1A(MIDDLE), .INITVAL_1B(MIDDLE), .INITVAL_1C(MIDDLE), .INITVAL_1D(MIDDLE), .INITVAL_1E(MIDDLE), .INITVAL_1F(MIDDLE))
    table_ram(.RST(1'b0),
    .CLKW(wclk), .CEW(write), .CSW0(1'b0), .CSW1(1'b0), .CSW2(1'b0), .BE0(1'b1), .BE1(1'b1),
    .ADW0(at[0]), .ADW1(at[1]), .ADW2(at[2]), .ADW3(at[3]), .ADW4(at[4]), .ADW5(at[5]), .ADW6(at[6]), .ADW7(at[7]), .ADW8(at[8]),
    .DI0(d[0]), .DI1(d[1]), .DI2(d[2]), .DI3(d[3]), .DI4(d[4]), .DI5(d[5]), .DI6(d[6]), .DI7(d[7]), .DI8(d[8]),
    .DI9(d[9]), .DI10(d[10]), .DI11(d[11]), .DI12(d[12]), .DI13(d[13]), .DI14(d[14]), .DI15(d[15]), .DI16(d[16]), .DI17(d[17]),
    .CLKR(clk), .CER(1'b1), .OCER(1'b1), .CSR0(1'b0), .CSR1(1'b0), .CSR2(1'b0),
    .ADR0(1'b0), .ADR1(1'b0), .ADR2(1'b0), .ADR3(1'b0),
    .ADR4(a[0]), .ADR5(a[1]), .ADR6(a[2]), .ADR7(a[3]), .ADR8(a[4]), .ADR9(a[5]), .ADR10(a[6]), .ADR11(a[7]), .ADR12(a[8]),
    .DO0(q[9]), .DO1(q[10]), .DO2(q[11]), .DO3(q[12]), .DO4(q[13]), .DO5(q[14]), .DO6(q[15]), .DO7(q[16]), .DO8(q[17]),
    .DO9(q[0]), .DO10(q[1]), .DO11(q[2]), .DO12(q[3]), .DO13(q[4]), .DO14(q[5]), .DO15(q[6]), .DO16(q[7]), .DO17(q[8]));
  always @(posedge clk) begin dac <= q[15:4]; sync <= q[0]; end
endmodule

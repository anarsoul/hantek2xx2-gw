// The third gateware for a scope, the acquisition and the generator that the firmware works with in place of
// Hantek's design: the clock of the capture with its divider, in board.v the input stages, the offsets and the
// generator, and in capture.v the capture with its trigger. Until the first write the input stages are at GND,
// the offsets and the DAC of the generator in the middle and the test signal low. It has not the largest and
// smallest codes, register 0c, and the amplitude and the offset of the generator, registers 1c and 1e, are in
// its table.
//
// Registers that are written, as Hantek's unless it says so. One is taken whole with its last byte, and
// not at all if there are fewer:
//   00  1 byte, for the input stage of channel 1; 01, for that of channel 2. Bits 0 and 3, the coils of
//       the relay, are taken back after 100 ms if no write does it, see board.v
//   02  1 byte. Bit 0: the trigger is on channel 1. Bit 1: no edge triggers. Bit 2: capture without a
//       trigger. Bits 3 and 4: neither the rising edge, 3 the falling one, 4 both. Bit 6: the output of
//       the generator is on
//   03  3 bytes, the lowest threshold of the trigger, its level and the highest threshold
//   06  2 bytes, the samples before the trigger; 08, 2 bytes, those after it
//   0a  2 bytes, the offset of channel 1; 0c, 2 bytes, that of channel 2
//   0e  1 byte. Bit 0: both halves of the ADC take one channel. Bits 2 and 3: channel 1 and 2 are on.
//       The clock of a half that none of them asks for stands still. Bit 4: channel 1 is put on the
//       half of channel 2 too, 5: channel 2 on that of channel 1; both together do neither
//   0f  4 bytes, the divider of the samples less one: all 32 bits count
//   13  not one of Hantek's. 2 bytes, the wait of an auto sweep for its trigger, in periods of 1.05 ms,
//       65536 clocks of 62.5 MHz. 100 at first
//   16  not one of Hantek's. 1 byte. Bit 0: the clock of the half of channel 1 is inverted, so that its data
//       is taken half a period earlier or later. Bit 2: the same for the half of channel 2. Bit 1: a pattern in
//       place of the ADC, for the byte at address a of the ring a[7:0] ^ a[12:8]
//   17  1 byte, starts a capture. Bit 0: an auto sweep. Bit 1: the roll
//   18  4 bytes, the frequency of the generator, times 2^32 / 250 MHz. Bit 31 does nothing
//   50 00  the wave table, see `generator` in board.v: one period, 512 numbers of 2 bytes, the high byte first.
//       Not as Hantek's: bits 15 to 4 are the code of the DAC, with the amplitude and the offset in it, and
//       bit 0 is the level of the test signal
//   c8 07  the divider of CLKOS less one, 3 to 63: CLKOS is 500 MHz divided by it
// Registers that are read:
//   00  status, as Hantek's; not complete from the write of register 17 on. Bit 6, the board has a generator,
//       is the level of a pad, and tells it while the output is off
//   01  2 bytes, the address of the trigger in pairs; 03, 2 bytes, the address after the last sample
//   05  the version, 47 57 03 01 00 00 f3 00
//   13  not one of Hantek's. 2 bytes, the address of the sample of the trigger in bytes: register 01
//       times two, and one more if it is the odd byte of the pair
// a4 01 reads the samples, from an address in bytes on, as Hantek's.
// Another register reads 0, and a write of it does nothing. The bytes of one read are of one moment.
module top(input clk25, input cs, input [7:0] adc1, input [7:0] adc2,
  output stage1_sel, output stage1_clk, output stage1_data,
  output stage2_sel, output stage2_clk, output stage2_data,
  output offset1, output offset2,
  output adc1_clk, output adc2_clk, output join1, output join2,
  output sync, output [11:0] dac, output dac_clk, output drive_n, inout fitted);
  // clk250, clk125 and clk have nothing to do with the divider. `sampling`, CLKOS, is 125 MHz until it is
  // written: nextpnr checks it for that, and it is never faster. Take whatever goes between it and the
  // others as going between clocks that have nothing to do with each other.
  wire clk250, sampling, clk, clk125, lock, settled;
  EHXPLLJ #(.CLKI_DIV(1), .CLKFB_DIV(10), .CLKOP_DIV(2), .CLKOS_DIV(4), .CLKOS2_DIV(8), .CLKOS3_DIV(4),
    .CLKOP_CPHASE(1), .CLKOS_CPHASE(3), .CLKOS2_CPHASE(7), .CLKOS3_CPHASE(3), .FEEDBK_PATH("CLKOP"), .PLL_USE_WB("ENABLED"))
    pll(.CLKI(clk25), .CLKFB(clk250), .CLKOP(clk250), .CLKOS(sampling), .CLKOS2(clk), .CLKOS3(clk125), .LOCK(lock),
    .RST(1'b0), .STDBY(1'b0), .PHASESEL0(1'b0), .PHASESEL1(1'b0), .PHASEDIR(1'b0), .PHASESTEP(1'b0), .LOADREG(1'b0),
    .PLLWAKESYNC(1'b0), .RESETM(1'b0), .RESETC(1'b0), .RESETD(1'b0), .ENCLKOP(1'b1), .ENCLKOS(1'b1), .ENCLKOS2(1'b1), .ENCLKOS3(1'b1));

  // The clocks of the ADC, half a period apart as Hantek's, each low while its half is not used. A LUT
  // each: nextpnr has no way from a global net to a pad, and does not know the registers of the pads.
  // The places of the two beside their pads are given, with the same delay from the clock to the pad, 1.9 ns:
  // where nextpnr put them itself they were up to 2.3 ns apart, which the interleaved sampling would show.
  wire on1, on2;
  reg turned1 = 0, turned2 = 0;    // bits 0 and 2 of register 16
  (* BEL = "X20Y5/SLICEC.K1" *) LUT4 #(.INIT(16'h6060))  // (A ^ B) && C
    clock1(.A(sampling), .B(turned1), .C(on1), .D(1'b0), .Z(adc1_clk));
  (* BEL = "X8Y2/SLICEA.K1" *) LUT4 #(.INIT(16'h9090))   // !(A ^ B) && C
    clock2(.A(sampling), .B(turned2), .C(on2), .D(1'b0), .Z(adc2_clk));

  // A register that is written: its bytes come into `word`, one after another, and with the last one
  // `sent` changes, a clock after both stand still. The same `word` is for all of them.
  wire [3:0] n; wire [7:0] rx, register; wire [6:0] at; wire put, idle, fetch, fills, taken;
  reg [31:0] word = 0; reg [4:0] number = 0; reg last = 0, sent = 0;
  reg [1:0] size;                  // the place of the last byte
  always @*
    case (at[6:2])
      5'h00, 5'h01, 5'h02, 5'h0e, 5'h16, 5'h17: size = 0;
      5'h06, 5'h08, 5'h0a, 5'h0c, 5'h13: size = 1;
      5'h03: size = 2;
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

  // 65536 clocks, 1.05 ms: the measure of time for the coils and for the wait of an auto sweep.
  reg [15:0] beat = 0; reg beats = 0;
  always @(posedge clk) begin beat <= beat + 1; beats <= &beat; end
  // The registers answer once the PLL was locked for one whole period of 131 us, so 0.13 to 0.26 ms after LOCK.
  reg half = 0; always @(posedge clk) half <= beat[13];
  settled waits_for_pll(.clk(clk), .lock(lock), .tick(half != beat[13]), .ready(settled));

  stages stages(.clk(clk), .t(beat[12:0]), .beats(beats), .wrote({last && number == 5'h01, last && number == 5'h00}),
    .word(word[7:0]), .sel({stage2_sel, stage1_sel}), .sck({stage2_clk, stage1_clk}),
    .sda({stage2_data, stage1_data}));

  wire [1:0] load;
  arrive arrive(.clk250(clk250), .sent(sent), .number(number), .load(load));
  offsets offsets(.clk250(clk250), .load(load), .word(word[15:0]), .pwm({offset2, offset1}));

  // The switches of the ADC, and the test register. They change at no fixed moment of the capture.
  reg pattern = 0; reg [1:0] join = 0;
  assign join1 = join[0], join2 = join[1];
  always @(posedge clk) begin
    if (last && number == 5'h0e) join <= word[5:4] == 2'b11 ? 2'b00 : word[5:4];
    if (last && number == 5'h16) begin turned1 <= word[0]; pattern <= word[1]; turned2 <= word[2]; end
  end

  // What is on this clock itself: the start, for the status, and the wait of an auto sweep.
  reg [1:0] starts = 0; reg auto = 0, roll = 0; reg [15:0] patience = 16'd100;
  always @(posedge clk) begin
    if (last && number == 5'h17) begin starts <= starts + 2'd1; auto <= word[0]; roll <= word[1]; end
    if (last && number == 5'h13) patience <= word[15:0];
  end

  // The address of the samples, in bytes. It comes with bytes 2 and 3; byte 8 is the first sample and is
  // taken after byte 6. In a write of the wave table it is that of the byte in it, up to 1024, its end.
  reg [12:0] address = 0; wire [7:0] sample;
  reg seventh = 0, around = 0;     // this byte is number 6 or a later one; the last address of the ring
  reg filling = 0;                 // this byte is one of the wave table
  always @(posedge clk) begin
    seventh <= n >= 7;
    filling <= fills && n >= 3 && !address[10];
    around <= address == 13'd6143;
    if (taken && fetch && n == 3) address[7:0] <= rx;
    else if (taken && fetch && n == 4) address[12:8] <= rx[4:0];
    else if (taken && fills && n == 2) address <= 13'd0;
    else if (taken && (fetch && seventh || filling)) address <= around ? 13'd0 : address + 13'd1;
  end

  // The generator. Its output stage is on while `drive_n` is low, and not driven it is off; the pad `fitted`
  // goes low with it as in Hantek's design, and tells while it is not driven whether there is a generator.
  // The clock of the DAC stands still while the output is off, and rises in the middle between two codes.
  reg running = 0; reg [7:0] upper = 0; reg [1:0] there = 0;
  always @(posedge clk) begin
    if (last && number == 5'h02) running <= word[6];
    if (taken && !address[0]) upper <= rx;
    there <= {there[0], fitted};
  end
  assign drive_n = running ? 1'b0 : 1'bz;
  assign fitted = running ? 1'b0 : 1'bz;
  // The place of its LUT is given, with 2.35 ns from the clock to the pad: the codes are there 1.6 to 3.5 ns after
  // the clock with most seeds, so there is as much time before the edge as after it.
  (* BEL = "X20Y9/SLICEB.K1" *) LUT4 #(.INIT(16'h4444))  // !A && B
    clock3(.A(clk125), .B(running), .C(1'b0), .D(1'b0), .Z(dac_clk));
  generator generator(.clk(clk125), .sent(sent), .number(number), .word(word[30:0]),
    .wclk(clk), .write(taken && filling && address[0]), .at(address[9:1]), .value({upper, rx}),
    .dac(dac), .sync(sync));

  wire ready, triggered, round; wire [1:0] heard_told; wire [2:0] state_told;
  wire [11:0] stop; wire [12:0] edge_at;
  reg ask = 0, expired = 0;
  capture capture(.clk(sampling), .sent(sent), .number(number), .word(word), .expired(expired),
    .adc1(adc1), .adc2(adc2), .pattern(pattern), .on1(on1), .on2(on2),
    .ask(ask), .ready(ready), .heard_told(heard_told), .state_told(state_told),
    .triggered_told(triggered), .round_told(round), .end_told(stop), .edge_told(edge_at),
    .rclk(clk), .address(address), .sample(sample));

  // What the capture tells is asked for again and again while no frame is on its way. The last answer is
  // there some 0.9 us after a frame begins at the slowest clock, before the frame asks for it, and stands
  // still for the rest of it. What is looked at at other times too is copied when it stands still.
  reg [2:0] readied = 0;
  reg [1:0] heard = 0; reg [2:0] state = 4;
  always @(posedge clk) begin
    readied <= {readied[1:0], ready};
    // `ask` is `ready` of the last answer turned over.
    if (readied[2] == ask) begin
      heard <= heard_told; state <= state_told;
      if (idle) ask <= ~ask;
    end
  end
  // The capture has not heard the last start yet: what it tells is of the one before.
  wire starting = heard != starts;

  // The wait of an auto sweep, from the state 2 on.
  reg [16:0] wait_left = 0;
  reg waits = 0;
  always @(posedge clk) begin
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
    status <= {1'b0, there[1], starting ? {3'd0, !roll, 2'd0} : {round, state, state == 4, triggered}};
  wire [11:0] stopped = starting ? 12'd0 : stop;
  reg [7:0] answer = 0;
  always @(posedge clk)
    if (fetch) answer <= sample;
    else case ({register, n})
      {8'h01, 4'd2}: answer <= edge_at[8:1];
      {8'h01, 4'd3}: answer <= {4'd0, edge_at[12:9]};
      {8'h03, 4'd2}: answer <= stopped[7:0];
      {8'h03, 4'd3}: answer <= {4'd0, stopped[11:8]};
      {8'h13, 4'd2}: answer <= edge_at[7:0];
      {8'h13, 4'd3}: answer <= {3'd0, edge_at[12:8]};
      {8'h05, 4'd2}: answer <= 8'h47;
      {8'h05, 4'd3}: answer <= 8'h57;
      {8'h05, 4'd4}: answer <= 8'h03;
      {8'h05, 4'd5}: answer <= 8'h01;
      {8'h05, 4'd8}: answer <= 8'hf3;
      default: answer <= register == 0 ? status : 8'h00;
    endcase
  spi_registers #(.DIVIDER(1)) spi(.clk(clk), .cs(cs), .ready(settled), .n(n), .rx(rx), .register(register), .at(at), .put(put),
    .idle(idle), .fetch(fetch), .fills(fills), .taken(taken), .answer(answer));
endmodule
